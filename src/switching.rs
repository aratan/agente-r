//! Cambio de backend y modelo en caliente (`/provider`, `/model`).
//!
//! Los perfiles con nombre viven en `.agent/providers.json`; el último usado
//! se recuerda en `.agent/session.json`. Todo cambio alcanza a los subagentes
//! nuevos porque actualiza `Orchestra`.

use std::sync::Arc;

use crate::agent::Agent;
use crate::models::{self, Model, ProbeError, Role};
use crate::orchestra::Orchestra;
use crate::profiles;
use crate::provider::{Backend, Kind};
use crate::session::{self, SavedSession};

/// Ejecuta `/provider ...` y devuelve el modelo que queda activo.
pub fn command(agent: &mut Agent, orchestra: &Arc<Orchestra>, rest: &str, current: &str) -> String {
    match rest {
        "list" => {
            list(orchestra);
            return current.to_string();
        }
        "test" => {
            test(orchestra, None);
            return current.to_string();
        }
        _ => {}
    }
    if let Some(name) = rest.strip_prefix("test ") {
        test(orchestra, Some(name.trim()));
        return current.to_string();
    }
    if let Some(name) = rest.strip_prefix("save ") {
        save(orchestra, name.trim(), current);
        return current.to_string();
    }
    // Una sola palabra que exista como perfil: cambiar a él.
    if !rest.contains(char::is_whitespace)
        && let Some(saved) = profiles::get(orchestra.workspace.root(), rest)
    {
        let hint = saved.model.clone().unwrap_or_else(|| current.to_string());
        return activate(agent, orchestra, backend_of(&saved), &hint);
    }
    let mut parts = rest.splitn(3, ' ');
    let kind = parts.next().unwrap_or("").trim().to_lowercase();
    let url = parts.next().unwrap_or("").trim();
    let token = parts.next().unwrap_or("").trim();
    let candidate = match kind.as_str() {
        "ollama" if !url.is_empty() => Backend::ollama(url),
        "llamacpp" | "llama" | "llama.cpp" | "llama-server" if !url.is_empty() => {
            Backend::llamacpp(url)
        }
        // Sin URL el comando cae en el uso: PolyStrata se autodetecta al arrancar,
        // y aquí hace falta saber a qué puerto apunta.
        "polystrata" | "strata" if !url.is_empty() => Backend::polystrata(url),
        _ => {
            eprintln!(
                "uso: /provider <nombre|ollama|llamacpp|polystrata> [url] [token-key]"
            );
            eprintln!("     /provider save <nombre> · list · test [nombre]");
            return current.to_string();
        }
    };
    // Sin token explícito no se envía cabecera: los servidores remotos
    // suelen no usar `--api-key`.
    activate(agent, orchestra, candidate.with_token_key(token), current)
}

/// `/model <nombre>` dentro del catálogo activo, recordado para el arranque.
pub fn model(agent: &mut Agent, orchestra: &Arc<Orchestra>, name: &str, current: &str) -> String {
    let catalog = orchestra.models();
    let resolved = match models::resolve(&catalog, name) {
        Some(found) if found.is_embedding() => {
            eprintln!("'{name}' es de embeddings, no sirve para chat");
            return current.to_string();
        }
        Some(found) => found.id.clone(),
        None => {
            if catalog.is_empty() {
                eprintln!("'{name}' no está en el catálogo del servidor");
            } else {
                eprintln!(
                    "'{name}' no está en el catálogo; disponibles: {}",
                    models::catalog(&catalog)
                );
            }
            return current.to_string();
        }
    };
    let backend = orchestra.backend();
    agent.set_provider(backend.provider(&resolved));
    if let Err(err) = session::save(orchestra.workspace.root(), &backend, &resolved) {
        eprintln!("aviso: no se pudo recordar el modelo: {err:#}");
    }
    println!("modelo activo: {resolved}");
    resolved
}

fn activate(
    agent: &mut Agent,
    orchestra: &Arc<Orchestra>,
    candidate: Backend,
    hint: &str,
) -> String {
    let catalog = match probe(&candidate) {
        Ok(list) if list.is_empty() => {
            eprintln!(
                "aviso: {} responde en {} pero no anuncia modelos",
                candidate.label(),
                candidate.url
            );
            return hint.to_string();
        }
        Ok(list) => list,
        Err(err) => {
            report(&err);
            return hint.to_string();
        }
    };
    let mut model = hint.to_string();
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
    // Los subagentes nuevos usan este backend y catálogo.
    orchestra.set_provider(candidate.clone(), catalog.clone());
    agent.set_provider(candidate.provider(&model));
    if let Err(err) = session::save(orchestra.workspace.root(), &candidate, &model) {
        eprintln!("aviso: no se pudo recordar el proveedor: {err:#}");
    }
    println!(
        "proveedor activo: {} · {}",
        candidate.label(),
        candidate.url
    );
    println!("modelos: {}", models::catalog(&catalog));
    println!("modelo activo: {model} (cámbialo con /model <nombre>)");
    model
}

fn save(orchestra: &Arc<Orchestra>, name: &str, current: &str) {
    let backend = orchestra.backend();
    match profiles::save(orchestra.workspace.root(), name, &backend, current) {
        Ok(()) => println!(
            "perfil guardado: {} ({} · {})",
            name.to_lowercase(),
            backend.label(),
            backend.url
        ),
        Err(err) => eprintln!("error: {err:#}"),
    }
}

fn list(orchestra: &Arc<Orchestra>) {
    let profiles = profiles::load(orchestra.workspace.root());
    if profiles.endpoints.is_empty() {
        println!("sin perfiles: guarda el actual con /provider save <nombre>");
        return;
    }
    for (name, saved) in &profiles.endpoints {
        let model = saved.model.as_deref().unwrap_or("(sin modelo)");
        println!("  {name}: {} · {} · {model}", saved.provider, saved.url);
    }
}

/// `/provider test [nombre]`: sondea los perfiles y resume qué responden.
fn test(orchestra: &Arc<Orchestra>, only: Option<&str>) {
    let profiles = profiles::load(orchestra.workspace.root());
    let selected: Vec<(String, SavedSession)> = match only {
        Some(name) => {
            let key = name.trim().to_lowercase();
            profiles
                .endpoints
                .get(&key)
                .cloned()
                .map(|saved| vec![(key, saved)])
                .unwrap_or_default()
        }
        None => profiles.endpoints.into_iter().collect(),
    };
    if selected.is_empty() {
        eprintln!("no hay perfiles guardados (usa /provider save <nombre>)");
        return;
    }
    for (name, saved) in selected {
        let backend = backend_of(&saved);
        match probe(&backend) {
            Ok(list) => {
                let loaded = list
                    .iter()
                    .find(|m| m.loaded == Some(true))
                    .map(|m| m.id.as_str())
                    .unwrap_or("-");
                println!(
                    "  ✓ {name}: {} · {} · {} modelo(s) · cargado: {loaded}",
                    backend.label(),
                    backend.url,
                    list.len()
                );
            }
            Err(err) => println!("  ✗ {name}: {} · {err}", backend.url),
        }
    }
}

fn backend_of(saved: &SavedSession) -> Backend {
    let backend = match saved.provider.as_str() {
        "ollama" => Backend::ollama(&saved.url),
        "polystrata" => Backend::polystrata(&saved.url),
        _ => Backend::llamacpp(&saved.url),
    };
    backend.with_token_key(saved.token_key.clone())
}

fn probe(backend: &Backend) -> Result<Vec<Model>, ProbeError> {
    match backend.kind {
        Kind::Ollama => models::probe_ollama(&backend.url),
        Kind::LlamaCpp => models::probe_llamacpp(&backend.url, &backend.token_key),
        Kind::PolyStrata => models::probe_polystrata(&backend.url),
    }
}

fn report(err: &ProbeError) {
    let pista = if err.unauthorized {
        "revisa el token-key: el servidor exige Authorization: Bearer"
    } else {
        "comprueba que el servidor escucha en esa URL y admite /v1"
    };
    eprintln!("error: {err}\n  pista: {pista}");
}
