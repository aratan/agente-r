//! Equivalencias silenciosas de `/model` y `/provider`: la misma lógica que
//! `switching.rs`, pero devolviendo el texto del resultado en vez de imprimirlo.

use std::sync::Arc;

use crate::agent::Agent;
use crate::models::{self, Role};
use crate::orchestra::Orchestra;
use crate::profiles;
use crate::provider::Backend;
use crate::rules;
use crate::session;

use super::quiet;

/// `/model <nombre>`: resuelve contra el catálogo y cambia en caliente.
/// Devuelve `(mensaje, modelo_nuevo)`; `modelo_nuevo` solo si el cambio cuajó.
pub fn model_command(
    agent: &mut Agent,
    orchestra: &Arc<Orchestra>,
    name: &str,
    current: &str,
) -> (String, Option<String>) {
    let name = name.trim();
    if name.is_empty() {
        return (
            format!("modelo activo: {current} · usa /model <nombre> para cambiarlo"),
            None,
        );
    }
    match quiet::resolve_model_name(&orchestra.models(), name) {
        Err(message) => (message, None),
        Ok(resolved) => {
            let backend = orchestra.backend();
            agent.set_provider(backend.provider(&resolved));
            let mut message = format!("modelo activo: {resolved}");
            if let Err(err) = session::save(&orchestra.workspace.root(), &backend, &resolved) {
                message.push_str(&format!("\naviso: no se pudo recordar: {err:#}"));
            }
            (message, Some(resolved))
        }
    }
}

/// `/provider ...`: espejo silencioso de `switching::command`.
pub fn provider_command(
    agent: &mut Agent,
    orchestra: &Arc<Orchestra>,
    rest: &str,
    current: &str,
) -> (String, Option<String>) {
    let rest = rest.trim();
    if rest.is_empty() {
        let backend = orchestra.backend();
        return (
            format!(
                "proveedor activo: {} · {} · modelo {}",
                backend.label(),
                backend.url,
                current
            ),
            None,
        );
    }
    let root = orchestra.workspace.root();
    if rest == "list" {
        return (quiet::profile_list(&root), None);
    }
    if rest == "test" {
        return (quiet::profile_test(&root, None), None);
    }
    if let Some(name) = rest.strip_prefix("test ") {
        return (quiet::profile_test(&root, Some(name.trim())), None);
    }
    if let Some(name) = rest.strip_prefix("save ") {
        return (
            quiet::profile_save(&root, name.trim(), &orchestra.backend(), current),
            None,
        );
    }
    // Una sola palabra que exista como perfil: cambiar a él.
    if !rest.contains(char::is_whitespace) {
        if let Some(saved) = profiles::get(&root, rest) {
            let hint = saved.model.clone().unwrap_or_else(|| current.to_string());
            return activate(agent, orchestra, &quiet::backend_of(&saved), &hint);
        }
    }
    let mut parts = rest.splitn(3, ' ');
    let kind = parts.next().unwrap_or("").trim().to_lowercase();
    let url = parts.next().unwrap_or("").trim();
    let token = parts.next().unwrap_or("").trim();
    match quiet::backend_from_kind(&kind, url, token) {
        Some(candidate) => activate(agent, orchestra, &candidate, current),
        None => (quiet::PROVIDER_USAGE.to_string(), None),
    }
}

/// Cambio en caliente tras sondear el candidato: orquesta + agente + sesión.
/// Catálogo vacío o sondeo fallido se tratan como en `switching::activate`.
fn activate(
    agent: &mut Agent,
    orchestra: &Arc<Orchestra>,
    candidate: &Backend,
    current: &str,
) -> (String, Option<String>) {
    let catalog = match quiet::probe(candidate) {
        Ok(list) if list.is_empty() => {
            return (
                format!(
                    "aviso: {} responde en {} pero no anuncia modelos",
                    candidate.label(),
                    candidate.url
                ),
                None,
            );
        }
        Ok(list) => list,
        Err(err) => {
            return (
                format!("error: {err}\n  pista: {}", quiet::probe_hint(&err)),
                None,
            );
        }
    };
    // El modelo actual sigue sirviendo en el nuevo catálogo; si no, se elige.
    let mut model = current.to_string();
    if models::resolve(&catalog, &model).is_none() {
        model = models::pick(&catalog, Role::Planner, &orchestra.specs)
            .or_else(|| {
                catalog
                    .iter()
                    .find(|m| !m.is_embedding())
                    .map(|m| m.id.clone())
            })
            .unwrap_or_default();
    }
    orchestra.set_provider(candidate.clone(), catalog.clone());
    agent.set_provider(candidate.provider(&model));
    let mut message = format!(
        "proveedor activo: {} · {}\nmodelos: {}\nmodelo activo: {model} (cámbialo con /model <nombre>)",
        candidate.label(),
        candidate.url,
        models::catalog(&catalog)
    );
    if let Err(err) = session::save(&orchestra.workspace.root(), candidate, &model) {
        message.push_str(&format!(
            "\naviso: no se pudo recordar el proveedor: {err:#}"
        ));
    }
    (message, Some(model))
}

/// `/code [on|off]`: recarga las reglas del proyecto y el recordatorio.
pub fn code_command(agent: &mut Agent, orchestra: &Arc<Orchestra>, arg: &str) -> String {
    match arg.trim() {
        "off" | "no" | "0" => {
            agent.set_code_mode(false);
            "modo código desactivado".to_string()
        }
        "" | "on" | "sí" | "si" | "1" => {
            agent.set_code_mode(true);
            match rules::load(&orchestra.workspace.root()) {
                Some(loaded) => {
                    // El resumen se lee antes de mover el bloque a las reglas.
                    let summary = loaded.summary();
                    agent.set_project_rules(Some(loaded.block));
                    format!(
                        "reglas de proyecto: {summary}\nmodo código activo: aplica las reglas del proyecto al generar código"
                    )
                }
                None => "aviso: no hay AGENTS.md ni .agent/rules.md en el workspace\nmodo código activo: aplica las reglas del proyecto al generar código".to_string(),
            }
        }
        other => format!("uso: /code [on|off] (recibido: {other})"),
    }
}
