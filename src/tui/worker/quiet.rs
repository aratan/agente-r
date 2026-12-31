//! Implementaciones sin impresión de `/model` y `/provider` (las funciones de
//! `switching` hacen `println!`/`eprintln!` y corromperían los frames del
//! TUI). Aquí todo se devuelve como texto para que la UI lo muestre.
//!
//! Las funciones de resolución y formateo son puras (sin red) y se prueban
//! aparte; el sondeo de endpoints sí habla con el servidor y no se prueba.

use std::path::Path;

use crate::memory::{self, Entry};
use crate::models::{self, Model, ProbeError};
use crate::profiles;
use crate::provider::{Backend, Kind};
use crate::session::SavedSession;

/// Texto de uso cuando `/provider` no reconoce el backend pedido.
pub const PROVIDER_USAGE: &str = "uso: /provider <nombre|ollama|llamacpp|polystrata> [url] [token-key]\n     /provider save <nombre> · list · test [nombre]";

/// Resuelve un nombre de modelo contra el catálogo: id canónico o mensaje de
/// error listo para mostrar (modelo de embeddings o fuera de catálogo).
pub fn resolve_model_name(catalog: &[Model], name: &str) -> Result<String, String> {
    match models::resolve(catalog, name) {
        Some(found) if found.is_embedding() => {
            Err(format!("'{name}' es de embeddings, no sirve para chat"))
        }
        Some(found) => Ok(found.id.clone()),
        None if catalog.is_empty() => Err(format!("'{name}' no está en el catálogo del servidor")),
        None => Err(format!(
            "'{name}' no está en el catálogo; disponibles: {}",
            models::catalog(catalog)
        )),
    }
}

/// Backend desde `<kind> <url> [token]`: sin URL o con kind desconocido, `None`
/// (el comando cae en el uso, como en `switching`).
pub fn backend_from_kind(kind: &str, url: &str, token: &str) -> Option<Backend> {
    if url.is_empty() {
        return None;
    }
    let backend = match kind {
        "ollama" => Backend::ollama(url),
        "llamacpp" | "llama" | "llama.cpp" | "llama-server" => Backend::llamacpp(url),
        "polystrata" | "strata" => Backend::polystrata(url),
        _ => return None,
    };
    Some(backend.with_token_key(token))
}

/// Backend de un perfil guardado, con su token.
pub fn backend_of(saved: &SavedSession) -> Backend {
    let backend = match saved.provider.as_str() {
        "ollama" => Backend::ollama(&saved.url),
        "polystrata" => Backend::polystrata(&saved.url),
        _ => Backend::llamacpp(&saved.url),
    };
    backend.with_token_key(saved.token_key.clone())
}

/// Pista para un fallo de sondeo: mala clave o endpoint muerto.
pub fn probe_hint(err: &ProbeError) -> &'static str {
    if err.unauthorized {
        "revisa el token-key: el servidor exige Authorization: Bearer"
    } else {
        "comprueba que el servidor escucha en esa URL y admite /v1"
    }
}

/// Sondea el catálogo de un backend según su clase.
pub fn probe(backend: &Backend) -> Result<Vec<Model>, ProbeError> {
    match backend.kind {
        Kind::Ollama => models::probe_ollama(&backend.url),
        Kind::LlamaCpp => models::probe_llamacpp(&backend.url, &backend.token_key),
        Kind::PolyStrata => models::probe_polystrata(&backend.url),
    }
}

/// `/models`: una línea por modelo, o el aviso de catálogo vacío.
pub fn models_text(catalog: &[Model], url: &str) -> String {
    if catalog.is_empty() {
        return format!("  sin modelos: {url} no anuncia ninguno");
    }
    catalog
        .iter()
        .map(models::describe)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `/memory`: últimos recuerdos, o aviso de memoria vacía.
pub fn memory_text(entries: &[&Entry]) -> String {
    if entries.is_empty() {
        return "  (sin recuerdos guardados)".to_string();
    }
    entries
        .iter()
        .map(|entry| {
            format!(
                "  {} [{}·v{}] {}",
                entry.id,
                entry.kind,
                entry.version,
                memory::truncate(&entry.text, 90)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `/provider list`: perfiles guardados, o aviso de que no hay ninguno.
pub fn profile_list(root: &Path) -> String {
    let profiles = profiles::load(root);
    if profiles.endpoints.is_empty() {
        return "sin perfiles: guarda el actual con /provider save <nombre>".to_string();
    }
    profiles
        .endpoints
        .iter()
        .map(|(name, saved)| {
            let model = saved.model.as_deref().unwrap_or("(sin modelo)");
            format!("  {name}: {} · {} · {model}", saved.provider, saved.url)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `/provider save <nombre>`: guarda el backend activo bajo ese nombre.
pub fn profile_save(root: &Path, name: &str, backend: &Backend, current: &str) -> String {
    match profiles::save(root, name, backend, current) {
        Ok(()) => format!(
            "perfil guardado: {} ({} · {})",
            name.to_lowercase(),
            backend.label(),
            backend.url
        ),
        Err(err) => format!("error: {err:#}"),
    }
}

/// `/provider test [nombre]`: sondea los perfiles y resume qué responden.
pub fn profile_test(root: &Path, only: Option<&str>) -> String {
    let profiles = profiles::load(root);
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
        return "no hay perfiles guardados (usa /provider save <nombre>)".to_string();
    }
    selected
        .iter()
        .map(|(name, saved)| {
            let backend = backend_of(saved);
            match probe(&backend) {
                Ok(list) => {
                    let loaded = list
                        .iter()
                        .find(|m| m.loaded == Some(true))
                        .map(|m| m.id.as_str())
                        .unwrap_or("-");
                    format!(
                        "  ✓ {name}: {} · {} · {} modelo(s) · cargado: {loaded}",
                        backend.label(),
                        backend.url,
                        list.len()
                    )
                }
                Err(err) => format!("  ✗ {name}: {} · {err}", backend.url),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Backend;
    use crate::session::SavedSession;

    fn model(id: &str) -> Model {
        Model {
            id: id.to_string(),
            params_b: 7.0,
            size_gb: 4.0,
            family: "qwen".to_string(),
            loaded: None,
            vision: false,
        }
    }

    #[test]
    fn resuelve_nombres_del_catalogo() {
        let catalog = vec![model("Qwen4-agent"), model("nomic-embed-text")];
        assert_eq!(
            resolve_model_name(&catalog, "qwen4-agent").unwrap(),
            "Qwen4-agent"
        );
        // Fuera de catálogo: mensaje con los disponibles.
        let err = resolve_model_name(&catalog, "otro").unwrap_err();
        assert!(err.contains("no está en el catálogo"), "{err}");
        assert!(err.contains("Qwen4-agent"), "{err}");
    }

    #[test]
    fn rechaza_modelos_de_embeddings() {
        let catalog = vec![model("nomic-embed-text")];
        let err = resolve_model_name(&catalog, "nomic-embed-text").unwrap_err();
        assert!(err.contains("embeddings"), "{err}");
    }

    #[test]
    fn catalogo_vacio_da_mensaje_distinto() {
        let err = resolve_model_name(&[], "cualquiera").unwrap_err();
        assert_eq!(err, "'cualquiera' no está en el catálogo del servidor");
    }

    #[test]
    fn construye_backends_por_tipo() {
        let backend = backend_from_kind("ollama", "http://127.0.0.1:11434", "123456").unwrap();
        assert_eq!(backend.url, "http://127.0.0.1:11434");
        assert_eq!(backend.token_key, "123456");
        assert!(backend_from_kind("llama.cpp", "http://x:8083/v1", "").is_some());
        assert!(backend_from_kind("polystrata", "http://y:9090", "").is_some());
        // Sin URL o con tipo desconocido: el comando cae en el uso.
        assert!(backend_from_kind("ollama", "", "").is_none());
        assert!(backend_from_kind("otro", "http://x", "").is_none());
    }

    #[test]
    fn la_pista_depende_del_fallo() {
        let sin_clave = ProbeError {
            message: "401".into(),
            unauthorized: true,
        };
        let muerto = ProbeError {
            message: "connection refused".into(),
            unauthorized: false,
        };
        assert!(probe_hint(&sin_clave).contains("token-key"));
        assert!(probe_hint(&muerto).contains("/v1"));
    }

    #[test]
    fn textos_de_modelos_y_memoria() {
        assert!(models_text(&[], "http://x").contains("no anuncia ninguno"));
        let texto = models_text(&[model("a"), model("b")], "http://x");
        assert!(texto.contains("a (7.0B, chat)"), "{texto}");
        assert!(texto.contains("b"), "{texto}");

        assert!(memory_text(&[]).contains("sin recuerdos"));
        let entry = Entry {
            id: "r1".into(),
            kind: "fact".into(),
            text: "un recuerdo".into(),
            tags: vec![],
            source: String::new(),
            created: 1,
            version: 2,
            hits: 0,
            useful: 0,
            vector: vec![],
        };
        let texto = memory_text(&[&entry]);
        assert!(texto.contains("r1 [fact·v2] un recuerdo"), "{texto}");
    }

    #[test]
    fn perfiles_vacios_y_guardados() {
        let ws = crate::workspace_for_tests("tui-quiet-perfiles");
        // Sin fichero: avisos sin tocar la red.
        assert!(profile_list(ws.root()).contains("sin perfiles"));
        assert!(profile_test(ws.root(), None).contains("no hay perfiles"));
        assert!(profile_test(ws.root(), Some("casa")).contains("no hay perfiles"));

        let backend = Backend::ollama("http://127.0.0.1:11434").with_token_key("");
        let guardado = profile_save(ws.root(), "Casa", &backend, "llama3");
        assert!(guardado.contains("perfil guardado: casa"), "{guardado}");
        let lista = profile_list(ws.root());
        assert!(lista.contains("casa: ollama"), "{lista}");
        assert!(lista.contains("llama3"), "{lista}");
    }

    #[test]
    fn backend_of_recupera_el_tipo_del_perfil() {
        let saved = SavedSession {
            provider: "polystrata".into(),
            url: "http://y:9090".into(),
            token_key: "tok".into(),
            model: None,
        };
        let backend = backend_of(&saved);
        assert_eq!(backend.url, "http://y:9090");
        assert_eq!(backend.token_key, "tok");
    }
}
