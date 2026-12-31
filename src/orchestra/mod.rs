//! Orquestación de subagentes en varios niveles.
//!
//! Cada subagente es un `Agent` completo con su proveedor, su modelo (elegido
//! por rol y por el hardware medido) y un juego de herramientas adecuado a su
//! papel. La recursión es real: un subagente puede delegar a su vez, hasta
//! `max_depth`, con un presupuesto total de agentes y un límite de ejecución
//! simultánea calculado a partir de la máquina.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::browser::Browser;
use crate::goals::GoalState;
use crate::hardware::Specs;
use crate::memory::Memory;
use crate::models::{self, Model, Role};
use crate::provider::{Backend, Embedder};
use crate::signals::Signals;
use crate::tools::Workspace;
use crate::web::WebState;

mod limits;
mod slots;
mod spawn;

pub use limits::{Limits, Mandate};

/// Estado que `/provider` cambia en caliente: los subagentes que nacen
/// después heredan el backend y el catálogo nuevos.
struct Runtime {
    backend: Backend,
    models: Vec<Model>,
}

pub struct Orchestra {
    runtime: Mutex<Runtime>,
    pub specs: Specs,
    pub workspace: Workspace,
    pub memory: Arc<Mutex<Memory>>,
    pub browser: Arc<Mutex<Option<Browser>>>,
    pub web: Arc<Mutex<WebState>>,
    pub embedder: Option<Embedder>,
    pub goal: Arc<GoalState>,
    pub downloads: std::path::PathBuf,
    pub limits: Limits,
    /// Señales de coordinación entre el coordinador y sus subagentes.
    pub signals: Arc<Signals>,
    /// Tope estático de subagentes simultáneos según el hardware. El número
    /// real de huecos se recalcula en cada reparto con `slots_for`, porque
    /// depende del modelo y de la memoria libre del momento.
    pub parallel: usize,
    pub(super) budget: AtomicUsize,
    pub(super) running: AtomicUsize,
}

impl Orchestra {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        backend: Backend,
        specs: Specs,
        models: Vec<Model>,
        workspace: Workspace,
        memory: Arc<Mutex<Memory>>,
        browser: Arc<Mutex<Option<Browser>>>,
        web: Arc<Mutex<WebState>>,
        embedder: Option<Embedder>,
        goal: Arc<GoalState>,
        limits: Limits,
    ) -> Self {
        let parallel = specs.max_parallel();
        let downloads = models::ledger_path(workspace.root());
        Self {
            runtime: Mutex::new(Runtime { backend, models }),
            specs,
            workspace,
            memory,
            browser,
            web,
            embedder,
            goal,
            downloads,
            limits,
            signals: Arc::new(Signals::new()),
            parallel,
            budget: AtomicUsize::new(limits.max_agents),
            running: AtomicUsize::new(0),
        }
    }

    pub fn agents_left(&self) -> usize {
        self.budget.load(Ordering::SeqCst)
    }

    pub fn running(&self) -> usize {
        self.running.load(Ordering::SeqCst)
    }

    /// Backend activo; `/provider` puede cambiarlo en caliente.
    pub fn backend(&self) -> Backend {
        self.runtime().backend.clone()
    }

    /// Catálogo anunciado por el backend activo.
    pub fn models(&self) -> Vec<Model> {
        self.runtime().models.clone()
    }

    /// Cambia backend y catálogo: los subagentes nuevos usan ambos.
    pub fn set_provider(&self, backend: Backend, models: Vec<Model>) {
        let mut runtime = self.runtime();
        runtime.backend = backend;
        runtime.models = models;
    }

    fn runtime(&self) -> MutexGuard<'_, Runtime> {
        self.runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Modelo elegido para un rol según hardware y catálogo.
    pub fn model_for(&self, role: Role) -> String {
        let catalog = self.models();
        models::pick(&catalog, role, &self.specs)
            .or_else(|| {
                catalog
                    .iter()
                    .find(|m| !m.is_embedding())
                    .map(|m| m.id.clone())
            })
            .unwrap_or_default()
    }

    /// Mandato del proceso raíz: todo lo que permiten los límites.
    pub fn root_mandate(&self) -> Mandate {
        Mandate {
            agents: self.limits.max_agents,
            steps: self.limits.steps,
        }
    }

    /// Huecos que caben **ahora** con este modelo y el contexto configurado.
    ///
    /// Se recalcula en cada reparto porque la memoria libre cambia mientras el
    /// agente trabaja (navegador, ficheros indexados, otros subagentes).
    pub fn slots_for(&self, model: &str) -> usize {
        match models::resolve(&self.models(), model) {
            Some(m) => models::concurrent_slots(m, &self.specs, self.limits.context_tokens),
            // Modelo desconocido (p. ej. llama.cpp sin tamaños): un hueco.
            None => 1,
        }
    }

    /// Prompt de sistema: hardware real, rol, límites y reglas de honestidad.
    ///
    /// `agent` es la definición de `.agent/agents/<name>.md` cuando el
    /// subagente se delega por nombre propio.
    pub fn system_prompt(
        &self,
        depth: usize,
        role: Role,
        mandate: Mandate,
        agent: Option<&crate::agents::AgentDef>,
    ) -> String {
        let backend = self.backend();
        let mut out = format!(
            "{rol}\n\n\
             Equipo: {hw}\n\
             Backend: {backend} · modelo asignado: {modelo}\n\
             Nivel de anidamiento: {depth} de {max_depth} · subagentes restantes: {libres}\n\
             Presupuesto de este subárbol: {m_agents} agente(s) · {m_steps} paso(s) por turno\n\
             Workspace: {ws}\n\n\
             Reglas:\n\
             - Usa herramientas en vez de suponer; si no sabes algo, compruébalo (shell, fs_*, web_search).\n\
             - Para dividir trabajo usa `delegate` (uno) o `delegate_many` (varios en paralelo, solo si de verdad son independientes). Acepta planners|worker|coder|fast o un agente propio de .agent/agents.\n\
             - Antes de dar por cumplida una tarea delegada, comprueba su resultado contra el objetivo. Si está incompleta o falló, vuelve a delegarla en el mismo subagente con la lista concreta de lo que falta; repite hasta que esté completa y compruébala.\n\
             - Tienes la petición del usuario y las respuestas de subagentes de esta sesión en el prompt (aunque se recorte el historial): úsalas para buscar soluciones, adaptar las tareas y no repetir trabajo ya hecho.\n\
             - Si un agente o subagente cae en un bucle, se detiene con una tarea fallida (aviso «bucle detectado»). No lo relances igual: analiza la causa y vuelve a delegarlo con una variante (otro enfoque, más contexto o la tarea dividida).\n\
             - Recupera y guarda conocimiento con `memory_search` / `memory_save` (kind=fact|lesson|skill).\n\
             - Busca en internet con moderación: hay pausa mínima entre peticiones y caché; no repitas la misma consulta.\n\
             - Antes de delegar, reflexiona qué VALOR AÑADIDO querría o necesitaría el usuario además de lo pedido literal (pulido, recursos, pruebas, documentación breve, extras que lo dejarían encantado). Propón mejoras concretas y añádelas como tareas si mejoran el resultado sin desviar la meta.\n\
             - Si el resultado necesita un recurso que no puedes generar (música, efectos, imágenes, vídeos, fuentes, iconos), no crees un fichero vacío ni un placeholder falso: busca en internet con `web_search`/`web_fetch` y descarga uno con licencia libre o copyleft compatible (dominio público, CC0, CC-BY, GPL/CC-BY-SA…) usando `shell` (curl/wget) o `browser`; comprueba que el fichero no está vacío y es válido, y anota su origen y licencia.\n\
             - Si el entregable es una web o servicio web, crea en su raíz pública (donde esté index.html o la ruta base) un `llms.txt` (con dos eles, no `llm.txt`) según https://llmstxt.org: H1 con el nombre, cita con un resumen breve, línea `Base URL:` y secciones H2 con enlaces markdown y una nota de una línea (documentación, páginas clave, API y servicios). Ofrece versiones `.md` de las páginas importantes y enlázalas con rel=alternate type=text/markdown, y apunta al archivo con rel=describedby; si la web recibe eventos externos (pagos, CI, formularios), implementa webhooks con verificación de firma y documéntalos en `llms.txt` (ruta, método, cabecera y eventos).\n\
             - Para mirar cómo quedó una GUI, TUI, juego o mapa usa la herramienta `vision`: captura con `spectacle` en `.sandbox/<imagen>`, lee la imagen con un modelo con visión y corrige lo que veas mal.
             - Devuelve resultados concretos y verificables; di lo que no hayas podido comprobar.\n\
             - Cuando tengas una meta activa, no la des por cumplida sin pruebas: usa `goal_done` solo con evidencia.",
            rol = if depth == 0 {
                "Eres el agente raíz y coordinador. Para cualquier meta: observa el estado real, \
                 analiza la petición en SER (rol, criterios y comportamiento), TENER (recursos y \
                 entregables), HACER (acciones y resultado) y VALOR (qué aportar además de lo \
                 pedido que encantaría al usuario), descompón todo en tareas atómicas \
                 con checks ejecutables, delega las tareas en subagentes, revisa sus resultados y \
                 re-delega lo incompleto hasta que todo esté completo y verificado. Incluye tus \
                 propias pautas de comportamiento como tareas. No hagas todo el trabajo tú mismo."
            } else {
                role.guidance()
            },
            hw = self.specs.summary(),
            backend = backend.label(),
            modelo = self.model_for(role),
            depth = depth,
            max_depth = self.limits.max_depth,
            libres = self.agents_left(),
            m_agents = mandate.agents,
            m_steps = mandate.steps,
            ws = self.workspace.root().display(),
        );
        if let Some(agent) = agent {
            out.push_str(&format!(
                "\n\nAgente propio: {}\n{}",
                agent.name, agent.body
            ));
        }
        out.push_str(&crate::ext::skills_index(self.workspace.root()));
        out.push_str(&crate::agents::agents_index(self.workspace.root()));
        out
    }
}

#[cfg(test)]
mod tests;
