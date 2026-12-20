//! Selección del backend al arrancar.
//!
//! Reutiliza lo recordado en `.agent/session.json`, respeta las banderas
//! explícitas y sondea el catálogo distinguiendo «caído» de «clave rechazada».

use std::path::Path;

use anyhow::{Result, bail};

use crate::cli::{self, env_or};
use crate::models::{self, Model};
use crate::provider::{Backend, Kind, POLYSTRATA_DEFAULT_URL};
use crate::session;

/// Devuelve el backend y el catálogo ya sondeados. Puede completar
/// `cfg.model` con el modelo recordado de la sesión anterior.
pub(crate) fn connect(cfg: &mut cli::Config, root: &Path) -> Result<(Backend, Vec<Model>)> {
    // Lo último elegido con `/provider` y `/model` se reutiliza si no hay
    // bandera explícita: no hace falta repetirlo en cada arranque.
    let saved = session::load(root);
    let endpoint = |slug: &str, key: &str, default: &str| -> String {
        saved
            .as_ref()
            .filter(|session| session.provider == slug)
            .map(|session| session.url.clone())
            .or_else(|| std::env::var(key).ok())
            .unwrap_or_else(|| default.to_string())
    };
    // Sin `-p` explícito, PolyStrata se prueba primero: si el motor está de pie
    // se queda con su catálogo ya sondeado en vez de gastar un segundo viaje.
    let mut probed = None;
    if !cfg.provider_set {
        let url = endpoint("polystrata", "POLYSTRATA_URL", POLYSTRATA_DEFAULT_URL);
        if let Ok(list) = models::probe_polystrata(&url)
            && !list.is_empty()
        {
            cfg.provider = "polystrata".into();
            probed = Some(list);
        } else if let Some(saved) = &saved {
            cfg.provider = saved.provider.clone();
        }
    }
    let backend = match cfg.provider.to_lowercase().as_str() {
        "ollama" => Backend::ollama(endpoint("ollama", "OLLAMA_URL", "http://127.0.0.1:11434")),
        "llamacpp" | "llama.cpp" | "llama" => Backend::llamacpp(endpoint(
            "llamacpp",
            "LLAMACPP_URL",
            "http://127.0.0.1:8083",
        )),
        "polystrata" => Backend::polystrata(endpoint(
            "polystrata",
            "POLYSTRATA_URL",
            POLYSTRATA_DEFAULT_URL,
        )),
        other => bail!("provider desconocido: {other} (usa ollama, llamacpp o polystrata)"),
    };
    // La clave: `--token-key` manda; luego la recordada; luego AGENT_TOKEN_KEY.
    let token_key = cfg
        .token_key
        .clone()
        .or_else(|| {
            saved
                .as_ref()
                .filter(|session| session.provider == backend.slug())
                .map(|session| session.token_key.clone())
        })
        .unwrap_or_else(|| env_or("AGENT_TOKEN_KEY", crate::provider::DEFAULT_TOKEN_KEY));
    let backend = backend.with_token_key(token_key);
    if cfg.model.is_none() {
        cfg.model = saved
            .as_ref()
            .filter(|session| session.provider == backend.slug())
            .and_then(|session| session.model.clone());
    }

    // Se distingue «el endpoint está caído» de «responde y no tiene modelos»:
    // lo primero se dice con la causa y cómo arreglarlo, no con un aviso tibio.
    let catalog = match probed {
        // Catálogo ya traído por la autodetección: no se sondea dos veces.
        Some(list) => Ok(list),
        None => match backend.kind {
            Kind::Ollama => models::probe_ollama(&backend.url),
            Kind::LlamaCpp => models::probe_llamacpp(&backend.url, &backend.token_key),
            Kind::PolyStrata => models::probe_polystrata(&backend.url),
        },
    };
    let models = match catalog {
        Ok(list) => {
            if list.is_empty() {
                eprintln!(
                    "aviso: {} responde pero no anuncia ningún modelo ({}); añade uno al router o usa `ollama pull`",
                    backend.label(),
                    backend.url
                );
            }
            list
        }
        Err(err) => {
            // Un 401/403 significa que el servidor está vivo y rechazó la clave:
            // decir «está caído» ahí mandaba a arrancar algo que ya corría.
            let (titulo, pista) = if err.unauthorized {
                (
                    format!(
                        "el endpoint {} rechazó la clave en {}",
                        backend.label(),
                        backend.url
                    ),
                    "revisa --token-key / AGENT_TOKEN_KEY: debe coincidir con el `--api-key` del servidor (por defecto 123456)".to_string(),
                )
            } else {
                (
                    format!(
                        "el endpoint {} está caído o no responde en {}",
                        backend.label(),
                        backend.url
                    ),
                    match backend.kind {
                        Kind::Ollama => {
                            "arranca `ollama serve` o apunta OLLAMA_URL al puerto correcto"
                        }
                        Kind::LlamaCpp => {
                            "arranca llama-swap/llama-server o apunta LLAMACPP_URL al puerto correcto"
                        }
                        Kind::PolyStrata => {
                            "arranca el motor PolyStrata o apunta POLYSTRATA_URL al puerto correcto"
                        }
                    }
                    .to_string(),
                )
            };
            bail!("{titulo}\n  causa: {err}\n  pista: {pista}");
        }
    };
    Ok((backend, models))
}
