//! Opciones del binario guardadas desde el TUI (`/max-steps 20`, `/reflect
//! off`...). Viven en `.agent/options.json`, se leen al arrancar como valores
//! por defecto y nunca pisan un flag explícito de la línea de comandos.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::cli::Config;

/// Claves que se pueden guardar (las mismas que los flags del binario).
pub const KEYS: [&str; 6] = [
    "max-steps",
    "max-depth",
    "max-agents",
    "goal-attempts",
    "reflect",
    "token-key",
];

/// Ruta del fichero de opciones.
pub fn path(root: &Path) -> PathBuf {
    root.join(".agent").join("options.json")
}

/// Pares clave/valor guardados, en orden estable.
pub fn load(root: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(path(root)) else {
        return Vec::new();
    };
    let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(&text) else {
        return Vec::new();
    };
    map.into_iter().collect()
}

/// Valida y guarda una opción; devuelve el aviso para el historial.
pub fn save(root: &Path, key: &str, value: &str) -> Result<String> {
    let key = key.trim().trim_start_matches('/');
    let value = value.trim();
    if !KEYS.contains(&key) {
        bail!("opción desconocida: {key} (usa /opciones)");
    }
    validate(key, value)?;
    let mut map: BTreeMap<String, String> = load(root).into_iter().collect();
    map.insert(key.to_string(), value.to_string());
    let file = path(root);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("no se pudo crear {}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&map)?;
    std::fs::write(&file, text)
        .with_context(|| format!("no se pudo escribir {}", file.display()))?;
    Ok(format!(
        "opción guardada: {key} = {value} · se aplica al reiniciar"
    ))
}

fn validate(key: &str, value: &str) -> Result<()> {
    match key {
        "reflect" => {
            if !matches!(value, "on" | "off" | "si" | "sí" | "no") {
                bail!("uso: /reflect on|off");
            }
        }
        "token-key" => {
            if value.is_empty() {
                bail!("uso: /token-key <clave>");
            }
        }
        _ => {
            let n: usize = value
                .parse()
                .with_context(|| format!("{key} necesita un número, no '{value}'"))?;
            if n == 0 {
                bail!("{key} debe ser mayor que 0");
            }
        }
    }
    Ok(())
}

/// Aplica lo guardado a la configuración, salvo los flags ya escritos.
pub fn apply(cfg: &mut Config, root: &Path) {
    for (key, value) in load(root) {
        if cfg.provided.iter().any(|flag| flag == &key) {
            continue;
        }
        match key.as_str() {
            "max-steps" => {
                if let Ok(n) = value.parse() {
                    cfg.max_steps = n;
                }
            }
            "max-depth" => {
                if let Ok(n) = value.parse() {
                    cfg.max_depth = n;
                }
            }
            "max-agents" => {
                if let Ok(n) = value.parse() {
                    cfg.max_agents = n;
                }
            }
            "goal-attempts" => {
                if let Ok(n) = value.parse() {
                    cfg.goal_attempts = n;
                }
            }
            "reflect" => cfg.reflect = !matches!(value.as_str(), "off" | "no"),
            "token-key" => cfg.token_key = Some(value),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_valida_y_aplica() {
        let ws = crate::workspace_for_tests("options");
        let root = ws.root();
        let msg = save(root, "max-steps", "20").expect("guarda");
        assert!(msg.contains("max-steps = 20"), "{msg}");
        save(root, "/reflect", "off").expect("guarda reflect");

        let mut cfg = Config::default();
        apply(&mut cfg, root);
        assert_eq!(cfg.max_steps, 20);
        assert!(!cfg.reflect);

        // Un flag explícito manda sobre lo guardado.
        let mut cfg = Config {
            provided: vec!["max-steps".to_string()],
            max_steps: 9,
            ..Config::default()
        };
        apply(&mut cfg, root);
        assert_eq!(cfg.max_steps, 9);
        assert!(!cfg.reflect);
    }

    #[test]
    fn rechaza_claves_y_valores_invalidos() {
        let ws = crate::workspace_for_tests("options-ko");
        let root = ws.root();
        assert!(save(root, "max-steps", "0").is_err());
        assert!(save(root, "max-steps", "muchos").is_err());
        assert!(save(root, "reflect", "quizá").is_err());
        assert!(save(root, "inventada", "1").is_err());
        assert!(load(root).is_empty());
    }
}
