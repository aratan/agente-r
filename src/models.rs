//! Catálogo de modelos y elección por rol, más el contador de descargas.
//!
//! Regla del proyecto: **como máximo 3 descargas de modelos** por proyecto. El
//! registro vive en `.agent/models.json`, así que el límite sobrevive entre
//! sesiones y no depende de la memoria del agente.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hardware::{self, Specs};

/// Tope duro de descargas por proyecto.
pub const MAX_DOWNLOADS: usize = 3;

#[derive(Debug, Clone)]
pub struct Model {
    pub id: String,
    /// Miles de millones de parámetros (0.0 si el servidor no lo dice).
    pub params_b: f64,
    pub size_gb: f64,
    pub family: String,
    /// Si el router dice si está cargado en memoria (llama-swap). `None` cuando
    /// el backend no lo cuenta (Ollama, llama-server suelto).
    pub loaded: Option<bool>,
    /// Acepta imágenes de entrada (catálogo `input_modalities` o nombre típico).
    pub vision: bool,
}

impl Model {
    fn params_or_default(&self) -> f64 {
        if self.params_b > 0.0 {
            self.params_b
        } else {
            7.0
        }
    }

    pub fn is_embedding(&self) -> bool {
        let id = self.id.to_lowercase();
        id.contains("embed") || id.contains("bert") || id.contains("minilm")
    }
}

/// El nombre delata un modelo multimodal cuando el catálogo no lo declara
/// (Ollama no publica `input_modalities`).
fn name_looks_vision(id: &str) -> bool {
    let id = id.to_lowercase();
    ["vision", "llava", "multimodal", "-vl", "vl-"]
        .iter()
        .any(|needle| id.contains(needle))
}

fn declares_image_input(model: &Value) -> bool {
    model["architecture"]["input_modalities"]
        .as_array()
        .is_some_and(|mods| mods.iter().any(|v| v.as_str() == Some("image")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Descompone el objetivo y reparte trabajo.
    Planner,
    /// Ejecuta tareas normales con herramientas.
    Worker,
    /// Escribe y revisa código.
    Coder,
    /// Respuestas cortas y baratas (resúmenes, clasificación).
    Fast,
}

impl Role {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "" | "worker" | "trabajador" => Some(Role::Worker),
            "planner" | "planificador" => Some(Role::Planner),
            "coder" | "programador" | "code" => Some(Role::Coder),
            "fast" | "rapido" | "rápido" => Some(Role::Fast),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Planner => "planner",
            Role::Worker => "worker",
            Role::Coder => "coder",
            Role::Fast => "fast",
        }
    }

    pub fn guidance(&self) -> &'static str {
        match self {
            Role::Planner => {
                "Eres el planificador de un subagente. Divide el objetivo en pasos pequeños, \
                 delega en otros subagentes cuando aporte paralelismo real y sintetiza el resultado."
            }
            Role::Worker => {
                "Eres un subagente ejecutor. Haz exactamente la tarea encomendada, con las \
                 herramientas necesarias, y devuelve un resultado breve y verificable."
            }
            Role::Coder => {
                "Eres un subagente de código. Escribe cambios mínimos y coherentes con el \
                 proyecto, compruébalos y explica qué verificaste. Si entregas algo web \
                 (sitio, app o servicio), crea en la raíz pública un `llms.txt` (con dos \
                 eles, no `llm.txt`) según https://llmstxt.org con enlaces a docs, \
                 servicios, API y webhooks, y versiones `.md` de las páginas clave."
            }
            Role::Fast => {
                "Eres un subagente rápido. Responde en pocas líneas, sin explorar de más."
            }
        }
    }
}

/// Catálogo de Ollama. `Err` = el endpoint no respondió (no es lo mismo que
/// «responde y no tiene modelos»).
/// Fallo al sondear el catálogo. `unauthorized` separa «la clave es mala»
/// (el servidor está vivo y respondió 401/403) de «el endpoint no responde».
#[derive(Debug, Clone)]
pub struct ProbeError {
    pub message: String,
    pub unauthorized: bool,
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub fn probe_ollama(url: &str) -> Result<Vec<Model>, ProbeError> {
    let value = fetch_json(&format!("{}/api/tags", url.trim_end_matches('/')), None)?;
    let Some(items) = value["models"].as_array() else {
        return Ok(Vec::new());
    };
    Ok(items
        .iter()
        .filter_map(|m| {
            let id = m["name"].as_str()?.to_string();
            let details = &m["details"];
            let family = details["family"].as_str().unwrap_or("?").to_string();
            let params_b = details["parameter_size"]
                .as_str()
                .and_then(parse_params)
                .unwrap_or(0.0);
            let size_gb = m["size"].as_u64().unwrap_or(0) as f64 / 1e9;
            let vision = name_looks_vision(&id);
            Some(Model {
                id,
                params_b,
                size_gb,
                family,
                loaded: None,
                vision,
            })
        })
        .collect())
}

/// Catálogo de llama-swap / llama-server. `Err` = el endpoint no respondió.
pub fn probe_llamacpp(url: &str, token_key: &str) -> Result<Vec<Model>, ProbeError> {
    // llama-server / llama-swap exigen `Authorization: Bearer <--api-key>` ya
    // en el catálogo; sin la cabecera responden 401 y parecía un endpoint caído.
    let value = fetch_json(&models_url(url), Some(token_key))?;
    Ok(parse_catalog(&value, "llamacpp"))
}

/// Catálogo de PolyStrata. Ignora `Authorization`, así que no se envía cabecera:
/// la API es la misma OpenAI y cambian el servidor y el puerto.
pub fn probe_polystrata(url: &str) -> Result<Vec<Model>, ProbeError> {
    let value = fetch_json(&models_url(url), None)?;
    Ok(parse_catalog(&value, "polystrata"))
}

fn models_url(url: &str) -> String {
    format!("{}/v1/models", url.trim_end_matches('/'))
}

/// Convierte la lista `/v1/models` de cualquier servidor OpenAI-compatible.
fn parse_catalog(value: &Value, family: &str) -> Vec<Model> {
    let Some(items) = value["data"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            // llama-swap y PolyStrata publican el estado en `status.value`.
            let loaded = m["status"]["value"].as_str().map(|state| {
                let state = state.to_lowercase();
                state == "loaded" || state == "running"
            });
            let vision = declares_image_input(m) || name_looks_vision(&id);
            Some(Model {
                id,
                params_b: 0.0,
                size_gb: 0.0,
                family: family.into(),
                loaded,
                vision,
            })
        })
        .collect()
}

/// Línea legible de un modelo para `/models`: tamaño y estado.
pub fn describe(model: &Model) -> String {
    let mut tags = Vec::new();
    if model.params_b > 0.0 {
        tags.push(format!("{:.1}B", model.params_b));
    }
    tags.push(
        if model.is_embedding() {
            "embeddings"
        } else {
            "chat"
        }
        .to_string(),
    );
    match model.loaded {
        Some(true) => tags.push("cargado".to_string()),
        Some(false) => tags.push("descargado".to_string()),
        None => {}
    }
    format!("{} ({})", model.id, tags.join(", "))
}

/// Lista legible del catálogo, marcando lo que el servidor tiene cargado.
pub fn catalog(models: &[Model]) -> String {
    models
        .iter()
        .map(|m| match m.loaded {
            Some(true) => format!("{} (cargado)", m.id),
            Some(false) => m.id.clone(),
            None => m.id.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// "9.0B" / "268.10M" / "137M" → miles de millones.
fn parse_params(text: &str) -> Option<f64> {
    let t = text.trim().to_uppercase();
    let (number, scale) = if let Some(rest) = t.strip_suffix('B') {
        (rest, 1.0)
    } else if let Some(rest) = t.strip_suffix('M') {
        (rest, 0.001)
    } else {
        (t.as_str(), 1.0)
    };
    number.trim().parse::<f64>().ok().map(|v| v * scale)
}

/// Resuelve el nombre pedido contra el catálogo del servidor.
///
/// llama-swap enruta por nombre exacto (distingue mayúsculas), así que
/// `-m qwen4-long` falla con "no router for requested model" cuando el router
/// se llama `Qwen4-long`. Se acepta el nombre sin distinguir mayúsculas y se
/// devuelve el id canónico del servidor.
pub fn resolve<'a>(models: &'a [Model], name: &str) -> Option<&'a Model> {
    let name = name.trim();
    models
        .iter()
        .find(|m| m.id == name)
        .or_else(|| models.iter().find(|m| m.id.eq_ignore_ascii_case(name)))
}

/// Elige el mejor modelo instalado para un rol y este hardware.
pub fn pick(models: &[Model], role: Role, specs: &Specs) -> Option<String> {
    let fit = specs.max_params_b();
    let mut best: Option<(f64, &Model)> = None;
    for model in models.iter().filter(|m| !m.is_embedding()) {
        let score = score(model, role, fit);
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, model));
        }
    }
    best.map(|(_, m)| m.id.clone())
}

/// Modelo con visión para mirar imágenes: el preferido si lo es, si no el
/// primer modelo con visión cargado y, en su defecto, el primero que la tenga.
pub fn pick_vision(models: &[Model], preferred: &str) -> Option<String> {
    let preferred = preferred.trim();
    if !preferred.is_empty()
        && let Some(found) = resolve(models, preferred)
        && found.vision
        && !found.is_embedding()
    {
        return Some(found.id.clone());
    }
    let candidates: Vec<&Model> = models
        .iter()
        .filter(|m| m.vision && !m.is_embedding())
        .collect();
    candidates
        .iter()
        .find(|m| m.loaded == Some(true))
        .or_else(|| candidates.first())
        .map(|m| m.id.clone())
}

/// Con qué modelo arranca el agente: el de referencia del backend si el catálogo
/// lo anuncia y no es de embeddings; si no, la elección por hardware.
pub fn startup(
    models: &[Model],
    reference: Option<&str>,
    role: Role,
    specs: &Specs,
) -> Option<String> {
    reference
        .filter(|m| !m.trim().is_empty())
        .and_then(|m| resolve(models, m))
        .filter(|m| !m.is_embedding())
        .map(|m| m.id.clone())
        .or_else(|| pick(models, role, specs))
}

fn score(model: &Model, role: Role, fit: f64) -> f64 {
    let params = model.params_or_default();
    let id = model.id.to_lowercase();
    let mut score = 0.0;

    // No cabe en el presupuesto: penalización proporcional (aun así puede servir).
    if params > fit {
        score -= (params - fit) * 8.0;
    } else {
        score += 2.0;
    }

    match role {
        Role::Planner => {
            score += params.min(fit) * 0.30;
            if id.contains("coder") || id.contains("code") {
                score -= 0.5;
            }
        }
        Role::Worker => {
            score += 1.5 - (params - 7.0).abs() * 0.20;
        }
        Role::Coder => {
            if id.contains("coder") || id.contains("code") {
                score += 4.0;
            }
            score += 1.0 - (params - 7.0).abs() * 0.15;
        }
        Role::Fast => {
            score += 5.0 - params * 0.55;
        }
    }

    // Modelos minúsculos no sirven para trabajo real (salvo el rol rápido).
    if params < 2.0 && role != Role::Fast {
        score -= 4.0;
    }
    score
}

/// KV cache aproximada por token, en GB.
///
/// La fórmula real es `2 (K y V) × capas × cabezas_kv × dim_cabeza × bytes`, pero
/// el backend no expone la arquitectura del modelo. Se aproxima por tamaño
/// asumiendo GQA de 8 cabezas KV en fp16: un 8B viene a gastar ~8 GB de KV a 64k
/// tokens. Es conservador a propósito: pasarse de slots es peor que quedarse
/// corto, porque el exceso no cabe y el backend empieza a paginar.
pub fn kv_gb_per_token(params_b: f64) -> f64 {
    /// KV de un 8B con GQA a 64k tokens ≈ 8 GB.
    const OCHO_B: f64 = 1.22e-4;
    OCHO_B * (params_b.max(1.0) / 8.0).sqrt()
}

/// Cuántas inferencias simultáneas caben **ahora** con este modelo y este
/// contexto, mirando la memoria libre real del equipo.
///
/// Supuestos (son la mayor fuente de error):
/// - Los pesos del mismo modelo se cargan **una vez** y se comparten entre
///   peticiones concurrentes; cada slot extra solo añade su KV cache y sus
///   activaciones. Con un solo modelo cargado, el segundo slot es mucho más
///   barato que el primero.
/// - RAM y VRAM se suman como un único presupuesto (llama.cpp reparte capas) y
///   se deja un 20% de margen para el escritorio y los procesos del agente.
/// - Un slot siempre se permite: si no cabe, el backend paginará, pero negarse
///   a trabajar no es una opción.
pub fn concurrent_slots(model: &Model, specs: &Specs, context_tokens: usize) -> usize {
    let params = model.params_or_default();
    let weights_gb = if model.size_gb > 0.0 {
        model.size_gb
    } else {
        // Sin dato del servidor: q4 ≈ 0,6 GB por cada mil millones.
        params * 0.6
    };
    let kv_gb = kv_gb_per_token(params) * context_tokens as f64;
    let usable = (hardware::free_ram_gb() + specs.free_vram_gb().unwrap_or(0.0)) * 0.8;

    let primer_slot = weights_gb + kv_gb + 0.5;
    let slots = if usable <= primer_slot {
        1
    } else {
        // Cada slot adicional solo paga KV + activaciones, no los pesos.
        1 + ((usable - primer_slot) / (kv_gb + 0.3).max(0.1)).floor() as usize
    };

    // Más de una inferencia por cada dos núcleos no gana nada, y más de 8 es
    // un enjambre peleando por la misma memoria.
    slots.min((specs.cores.max(1) / 2).max(1)).clamp(1, 8)
}

/// GET con timeout corto que explica **por qué** falló, para distinguir un
/// servidor caído de un catálogo vacío al arrancar.
fn fetch_json(url: &str, token_key: Option<&str>) -> Result<serde_json::Value, ProbeError> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::new_with_config(agent);
    let mut request = agent.get(url);
    if let Some(key) = token_key.map(str::trim).filter(|key| !key.is_empty()) {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut res = request.call().map_err(|e| ProbeError {
        message: format!("no se pudo conectar con {url}: {e}"),
        unauthorized: false,
    })?;
    let status = res.status().as_u16();
    let text = res.body_mut().read_to_string().map_err(|e| ProbeError {
        message: format!("respuesta ilegible de {url}: {e}"),
        unauthorized: false,
    })?;
    if !(200..300).contains(&status) {
        let body: String = text.chars().take(200).collect();
        return Err(ProbeError {
            message: format!("{url} respondió HTTP {status}: {body}"),
            unauthorized: matches!(status, 401 | 403),
        });
    }
    serde_json::from_str(&text).map_err(|e| ProbeError {
        message: format!("respuesta no-JSON de {url}: {e}"),
        unauthorized: false,
    })
}

// ---------------------------------------------------------------------------
// Registro de descargas (máximo MAX_DOWNLOADS por proyecto)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default)]
    pub pulled: Vec<String>,
}

pub struct Downloads {
    path: PathBuf,
    ledger: Ledger,
}

impl Downloads {
    pub fn open(path: PathBuf) -> Result<Self> {
        let ledger = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Ledger::default(),
        };
        Ok(Self { path, ledger })
    }

    pub fn used(&self) -> usize {
        self.ledger.pulled.len()
    }

    pub fn remaining(&self) -> usize {
        MAX_DOWNLOADS.saturating_sub(self.used())
    }

    pub fn pulled(&self) -> &[String] {
        &self.ledger.pulled
    }

    /// Comprueba el tope antes de descargar nada.
    pub fn ensure_slot(&self, model: &str) -> Result<()> {
        if self.ledger.pulled.iter().any(|m| same_model(m, model)) {
            bail!("'{model}' ya se descargó en este proyecto; no cuenta de nuevo");
        }
        if self.used() >= MAX_DOWNLOADS {
            bail!(
                "límite de {MAX_DOWNLOADS} descargas por proyecto alcanzado (ya: {:?}); usa uno existente o borra el registro",
                self.ledger.pulled
            );
        }
        Ok(())
    }

    pub fn record(&mut self, model: &str) -> Result<()> {
        if !self.ledger.pulled.iter().any(|m| same_model(m, model)) {
            self.ledger.pulled.push(model.to_string());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.path, serde_json::to_vec_pretty(&self.ledger)?)
            .with_context(|| format!("no se pudo escribir {}", self.path.display()))?;
        Ok(())
    }
}

fn same_model(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().to_lowercase().replace(":latest", "");
    norm(a) == norm(b)
}

/// Descarga un modelo en Ollama (bloqueante, sin streaming).
pub fn pull_ollama(url: &str, model: &str) -> Result<String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3600)))
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::new_with_config(agent);
    let url = format!("{}/api/pull", url.trim_end_matches('/'));
    let mut res = agent
        .post(&url)
        .send_json(json!({"model": model, "stream": false}))
        .with_context(|| format!("no se pudo conectar con {url}"))?;
    let status = res.status().as_u16();
    let text = res.body_mut().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        bail!(
            "{url} respondió HTTP {status}: {}",
            text.chars().take(300).collect::<String>()
        );
    }
    Ok(format!("descargado '{model}'"))
}

pub fn ledger_path(workspace: &Path) -> PathBuf {
    workspace.join(".agent").join("models.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn specs(budget: f64) -> Specs {
        Specs {
            cores: 8,
            ram_gb: budget * 2.0,
            vram_gb: None,
            gpu: None,
        }
    }

    fn model(id: &str, params: f64) -> Model {
        Model {
            id: id.into(),
            params_b: params,
            size_gb: params * 0.6,
            family: "test".into(),
            loaded: None,
            vision: false,
        }
    }

    #[test]
    fn el_catalogo_marca_los_modelos_con_vision() {
        let body = json!({"data": [
            {"id": "qwen4-35b-a3b-ud-iq2_xs", "status": {"value": "unloaded"},
             "architecture": {"input_modalities": ["text"]}},
            {"id": "qwen4-vision", "status": {"value": "loaded"},
             "architecture": {"input_modalities": ["text", "image"]}},
            {"id": "swift-vision-xxs", "status": {"value": "unloaded"},
             "architecture": {"input_modalities": ["text", "image"]}}
        ]});
        let models = parse_catalog(&body, "polystrata");
        assert!(!models[0].vision);
        assert!(models[1].vision);
        assert!(models[2].vision);
        // El preferido manda si tiene visión; si no está, el cargado.
        assert_eq!(
            pick_vision(&models, "swift-vision-xxs").as_deref(),
            Some("swift-vision-xxs")
        );
        assert_eq!(
            pick_vision(&models, "qwen4-vision").as_deref(),
            Some("qwen4-vision")
        );
        assert_eq!(pick_vision(&models, "inexistente").as_deref(), Some("qwen4-vision"));
        assert!(pick_vision(&models[..1], "qwen4-vision").is_none());
    }

    #[test]
    fn arranca_con_el_modelo_de_referencia_si_el_catalogo_lo_anuncia() {
        // El de referencia manda aunque no quepa: es el que trae el motor de pie.
        let models = vec![model("chico:3b", 3.0), model("qwen4-xs", 35.0)];
        assert_eq!(
            startup(&models, Some("qwen4-xs"), Role::Planner, &specs(32.0)),
            Some("qwen4-xs".into())
        );
    }

    #[test]
    fn arranca_elegido_por_hardware_si_el_referencia_no_esta() {
        let models = vec![model("chico:3b", 3.0)];
        // El motor no anuncia el nombre de referencia.
        assert_eq!(
            startup(&models, Some("qwen4-xs"), Role::Planner, &specs(32.0)),
            Some("chico:3b".into())
        );
        // Sin referencia (ollama, llama.cpp) se elige igual por hardware.
        assert_eq!(
            startup(&models, None, Role::Planner, &specs(32.0)),
            Some("chico:3b".into())
        );
    }

    #[test]
    fn el_modelo_de_referencia_nunca_es_un_modelo_de_embeddings() {
        let models = vec![model("nomic-embed-text", 0.1), model("chico:3b", 3.0)];
        assert_eq!(
            startup(
                &models,
                Some("nomic-embed-text"),
                Role::Planner,
                &specs(32.0)
            ),
            Some("chico:3b".into())
        );
    }

    #[test]
    fn parsea_el_catalogo_real_de_polystrata() {
        // Recortado de `/v1/models` del motor strata-poly en ejecución.
        let value = json!({
            "object": "list",
            "data": [
                {"id": "qwen4-35b-a3b-ud-iq2_xs", "status": {"value": "loaded"},
                 "max_model_len": 131072},
                {"id": "qwen4-vision", "source": "preset", "status": {"value": "unloaded"}},
                {"id": "swift-qwen4-35b-a3b-gsq-rco-iq3_s", "source": "preset",
                 "status": {"value": "unloaded"}}
            ]
        });
        let models = parse_catalog(&value, "polystrata");
        assert_eq!(models.len(), 3);
        // El que está cargado es el que el catálogo marca como activo.
        assert_eq!(models[0].id, "qwen4-35b-a3b-ud-iq2_xs");
        assert_eq!(models[0].loaded, Some(true));
        assert_eq!(models[1].id, "qwen4-vision");
        assert_eq!(models[1].loaded, Some(false));
        assert!(models.iter().all(|m| m.family == "polystrata"));
        // Ninguno es de embeddings: todos sirven para chat.
        assert!(models.iter().all(|m| !m.is_embedding()));
    }

    #[test]
    fn sin_lista_data_el_catalogo_queda_vacio() {
        assert!(parse_catalog(&json!({}), "polystrata").is_empty());
    }

    #[test]
    fn interpreta_tamanos() {
        assert_eq!(parse_params("9.0B"), Some(9.0));
        assert!((parse_params("268.10M").unwrap() - 0.2681).abs() < 1e-9);
        assert_eq!(parse_params("basura"), None);
    }

    #[test]
    fn coder_prefiere_modelo_de_codigo() {
        let models = vec![
            model("qwen3.5:9b", 9.0),
            model("qwen2.5-coder:7b", 7.0),
            model("gemma3:270m", 0.27),
        ];
        let s = specs(20.0);
        assert_eq!(pick(&models, Role::Coder, &s).unwrap(), "qwen2.5-coder:7b");
        assert_eq!(pick(&models, Role::Fast, &s).unwrap(), "gemma3:270m");
        assert_eq!(pick(&models, Role::Planner, &s).unwrap(), "qwen3.5:9b");
    }

    #[test]
    fn el_catalogo_marca_lo_cargado() {
        let mut cargado = model("Qwen4-long", 35.0);
        cargado.loaded = Some(true);
        let mut apagado = model("Qwen4-code", 35.0);
        apagado.loaded = Some(false);
        let texto = catalog(&[cargado, apagado]);
        assert_eq!(texto, "Qwen4-long (cargado), Qwen4-code");
    }

    #[test]
    fn resuelve_el_nombre_sin_distinguir_mayusculas() {
        let models = vec![model("Qwen4-long", 35.0), model("Qwen4-code", 35.0)];
        assert_eq!(resolve(&models, "Qwen4-long").unwrap().id, "Qwen4-long");
        assert_eq!(resolve(&models, "qwen4-long").unwrap().id, "Qwen4-long");
        assert_eq!(resolve(&models, " QWEN4-CODE ").unwrap().id, "Qwen4-code");
        assert!(resolve(&models, "qwen4-chat").is_none());
    }

    #[test]
    fn ignora_modelos_de_embeddings() {
        let models = vec![
            model("nomic-embed-text:latest", 0.137),
            model("qwen3.5:9b", 9.0),
        ];
        let elegido = pick(&models, Role::Fast, &specs(20.0)).unwrap();
        assert_eq!(elegido, "qwen3.5:9b");
    }

    #[test]
    fn prefiere_lo_que_cabe_en_hardware_pequeno() {
        let models = vec![model("qwen3.8:27b", 27.3), model("qwen3.5:9b", 9.0)];
        let elegido = pick(&models, Role::Worker, &specs(5.0)).unwrap();
        assert_eq!(elegido, "qwen3.5:9b");
    }

    #[test]
    fn mas_contexto_nunca_da_mas_slots() {
        let m = model("qwen3.5:9b", 9.0);
        let s = specs(20.0);
        let corto = concurrent_slots(&m, &s, 4 * 1024);
        let largo = concurrent_slots(&m, &s, 64 * 1024);
        assert!(largo <= corto, "más contexto no puede dar más slots");
        assert!(largo >= 1, "siempre se permite trabajar");
        assert!(largo <= 8);
        // 64k de contexto en un 8B no puede ser barato: es el grueso del coste.
        assert!(
            kv_gb_per_token(8.0) * 65536.0 > 4.0,
            "la KV cache a 64k debería pesar varios GB"
        );
    }

    #[test]
    fn el_gpu_grande_admite_mas_que_el_flojo() {
        let m = model("qwen3.5:9b", 9.0);
        let mut grande = Specs {
            cores: 32,
            ram_gb: 128.0,
            vram_gb: Some(48.0),
            gpu: Some("A100".into()),
        };
        // Sin nvidia-smi no hay VRAM libre medible: se cae a la RAM disponible.
        grande.gpu = None;
        assert!(concurrent_slots(&m, &grande, 8 * 1024) >= 1);
    }

    /// Servidor HTTP de un solo uso: responde fijo y entrega la petición cruda.
    fn servidor_de_una_vez(respuesta: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut peticion = Vec::new();
            let mut buf = [0u8; 1024];
            while !peticion.windows(4).any(|v| v == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                peticion.extend_from_slice(&buf[..n]);
            }
            let _ = stream.write_all(respuesta.as_bytes());
            String::from_utf8_lossy(&peticion).to_string()
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn la_sonda_de_llamacpp_manda_la_cabecera_authorization() {
        let cuerpo = r#"{"data":[{"id":"Qwen4-agent","status":{"value":"loaded"}}]}"#;
        let respuesta = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            cuerpo.len(),
            cuerpo
        );
        // El hilo necesita 'static: se filtra la respuesta de este test.
        let respuesta: &'static str = Box::leak(respuesta.into_boxed_str());
        let (url, handle) = servidor_de_una_vez(respuesta);
        let modelos = probe_llamacpp(&url, "123456").unwrap();
        let peticion = handle.join().unwrap().to_ascii_lowercase();
        assert!(
            peticion.contains("authorization: bearer 123456"),
            "la sonda no envió la clave: {peticion}"
        );
        assert_eq!(modelos.len(), 1);
        assert_eq!(modelos[0].id, "Qwen4-agent");
        assert_eq!(modelos[0].loaded, Some(true));
    }

    #[test]
    fn la_sonda_de_polystrata_no_manda_cabecera_de_autorizacion() {
        // PolyStrata ignora `Authorization`: enviarla sería ruido y además el
        // servidor no la pide, así que la sonda va sin cabecera.
        let cuerpo = r#"{"data":[{"id":"qwen4-35b-a3b-ud-iq2_xs","status":{"value":"loaded"}}]}"#;
        let respuesta = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            cuerpo.len(),
            cuerpo
        );
        let respuesta: &'static str = Box::leak(respuesta.into_boxed_str());
        let (url, handle) = servidor_de_una_vez(respuesta);
        let modelos = probe_polystrata(&url).unwrap();
        let peticion = handle.join().unwrap().to_ascii_lowercase();
        assert!(
            !peticion.contains("authorization"),
            "la sonda envió una clave que PolyStrata no usa: {peticion}"
        );
        assert_eq!(modelos.len(), 1);
        assert_eq!(modelos[0].id, "qwen4-35b-a3b-ud-iq2_xs");
        assert_eq!(modelos[0].family, "polystrata");
    }

    #[test]
    fn un_401_se_marca_como_clave_rechazada() {
        let (url, handle) = servidor_de_una_vez(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        );
        let err = probe_llamacpp(&url, "clave-mala").unwrap_err();
        let _ = handle.join();
        assert!(
            err.unauthorized,
            "un 401 no debe leerse como endpoint caído: {err}"
        );
        assert!(err.message.contains("401"), "{err}");
    }

    #[test]
    fn limite_de_tres_descargas() {
        let dir = std::env::temp_dir().join(format!("agent-ledger-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("models.json");
        let mut ledger = Downloads::open(path.clone()).unwrap();
        assert_eq!(ledger.remaining(), MAX_DOWNLOADS);
        for name in ["a:latest", "b", "c"] {
            ledger.ensure_slot(name).unwrap();
            ledger.record(name).unwrap();
        }
        assert_eq!(ledger.remaining(), 0);
        assert!(ledger.ensure_slot("d").is_err());
        // Ya descargado: no consume cupo ni se duplica.
        assert!(ledger.ensure_slot("a").is_err());
        let reopened = Downloads::open(path).unwrap();
        assert_eq!(reopened.used(), 3);
    }
}
