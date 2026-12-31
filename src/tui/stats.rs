//! Contadores del TUI: tokens estimados, tiempo trabajando y sueldo a 100 €/h.
//!
//! Hay dos niveles: la **sesión** (lo que llevas en esta ejecución) y el
//! **proyecto** (`/proyecto <nombre>`), que se guarda en
//! `.agent/projects.json` para que el total sobreviva al cierre.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Tarifa con la que se valora el tiempo trabajado.
pub const RATE_EUR_HOUR: f64 = 100.0;

/// Caracteres por token en la estimación (≈4 en texto normal).
const CHARS_PER_TOKEN: usize = 4;

/// Acumulado de un proyecto: segundos trabajados y tokens.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Tally {
    pub secs: f64,
    pub tokens: u64,
}

impl Tally {
    /// Valor del tiempo trabajado a [`RATE_EUR_HOUR`].
    pub fn cost(&self) -> f64 {
        self.secs / 3600.0 * RATE_EUR_HOUR
    }

    pub fn add_secs(&mut self, secs: f64) {
        self.secs += secs;
    }

    pub fn add_tokens(&mut self, tokens: u64) {
        self.tokens += tokens;
    }
}

/// Estado de los contadores de la sesión y de los proyectos guardados.
#[derive(Debug)]
pub struct Stats {
    pub session: Tally,
    pub projects: BTreeMap<String, Tally>,
    /// Proyecto activo (`None` = sin proyecto).
    pub project: Option<String>,
    /// Qué hace la música ahora mismo ("" = nada).
    pub music: String,
    /// Fichero de totales; `None` en las pruebas sin disco.
    path: Option<PathBuf>,
    /// Último instante contabilizado.
    last: Instant,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            session: Tally::default(),
            projects: BTreeMap::new(),
            project: None,
            music: String::new(),
            path: None,
            last: Instant::now(),
        }
    }
}

impl Stats {
    /// Lee los totales de `.agent/projects.json` (si falta, empieza vacío).
    pub fn open(root: &Path) -> Self {
        let path = root.join(".agent").join("projects.json");
        let projects = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            projects,
            path: Some(path),
            ..Self::default()
        }
    }

    /// Suma a la sesión (y al proyecto) el tiempo desde el último tick,
    /// solo si hay trabajo en vuelo.
    pub fn tick(&mut self, busy: bool) {
        let now = Instant::now();
        let secs = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        if !busy {
            return;
        }
        self.session.add_secs(secs);
        if let Some(tally) = self.current_mut() {
            tally.add_secs(secs);
        }
    }

    /// Estima los tokens de un texto y los suma a la sesión y al proyecto.
    pub fn add_text(&mut self, text: &str) {
        let tokens = estimate_tokens(text);
        self.session.add_tokens(tokens);
        if let Some(tally) = self.current_mut() {
            tally.add_tokens(tokens);
        }
    }

    /// Fija el proyecto activo (`""` lo quita); devuelve el aviso.
    pub fn select(&mut self, name: &str) -> String {
        let name = name.trim();
        if name.is_empty() {
            self.project = None;
            return "proyecto: ninguno".to_string();
        }
        self.project = Some(name.to_string());
        let tally = self.projects.entry(name.to_string()).or_default();
        format!(
            "proyecto: {name} · acumulado {} · {}",
            human_time(tally.secs),
            human_cost(tally.cost())
        )
    }

    /// Texto de `/proyecto` sin argumento: proyecto activo y todos los totales.
    pub fn report(&self) -> String {
        let mut text = format!(
            "proyecto activo: {}\nsesión: {} · {} token(s) · {}",
            self.project.as_deref().unwrap_or("(ninguno)"),
            human_time(self.session.secs),
            self.session.tokens,
            human_cost(self.session.cost())
        );
        if self.projects.is_empty() {
            return format!("{text}\nno hay proyectos guardados (usa /proyecto <nombre>)");
        }
        text.push_str("\nproyectos:");
        for (name, tally) in &self.projects {
            let mark = if self.project.as_deref() == Some(name.as_str()) {
                " *"
            } else {
                ""
            };
            text.push_str(&format!(
                "\n  {name}{mark}: {} · {} token(s) · {}",
                human_time(tally.secs),
                tally.tokens,
                human_cost(tally.cost())
            ));
        }
        text
    }

    /// Filas etiqueta/valor para la columna derecha.
    pub fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            (
                "Proyecto".to_string(),
                self.project
                    .clone()
                    .unwrap_or_else(|| "(ninguno)".to_string()),
            ),
            ("Tokens".to_string(), human_tokens(self.session.tokens)),
            ("Tiempo".to_string(), human_time(self.session.secs)),
            ("Sueldo".to_string(), human_cost(self.session.cost())),
        ];
        if let Some(tally) = self.current() {
            rows.push((
                "Total proy.".to_string(),
                format!("{} · {}", human_time(tally.secs), human_cost(tally.cost())),
            ));
        }
        if !self.music.is_empty() {
            rows.push(("Música".to_string(), self.music.clone()));
        }
        rows
    }

    /// Guarda los totales; sin ruta (pruebas) no hace nada.
    pub fn save(&self) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("no se pudo crear {}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(&self.projects)?;
        std::fs::write(path, text)
            .with_context(|| format!("no se pudo escribir {}", path.display()))
    }

    /// Igual que [`Stats::save`], pero un fallo de disco no corta el TUI.
    pub fn save_quiet(&self) {
        let _ = self.save();
    }

    fn current(&self) -> Option<&Tally> {
        self.project
            .as_ref()
            .and_then(|name| self.projects.get(name))
    }

    fn current_mut(&mut self) -> Option<&mut Tally> {
        let name = self.project.clone()?;
        Some(self.projects.entry(name).or_default())
    }
}

/// Estimación por caracteres: suficiente para saber cuánto se gasta.
pub fn estimate_tokens(text: &str) -> u64 {
    text.chars().count().div_ceil(CHARS_PER_TOKEN) as u64
}

/// Tokens abreviados: `999`, `1.2k`, `3.4M`.
pub fn human_tokens(tokens: u64) -> String {
    match tokens {
        0..1000 => tokens.to_string(),
        1000..1_000_000 => format!("{:.1}k", tokens as f64 / 1000.0),
        _ => format!("{:.1}M", tokens as f64 / 1_000_000.0),
    }
}

/// Tiempo legible: `7s`, `12m 03s`, `2h 05m`.
pub fn human_time(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

/// Dinero con coma decimal: `20,05 €`.
pub fn human_cost(eur: f64) -> String {
    format!("{eur:.2} €").replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_tiempo_y_el_sueldo_se_formatean() {
        assert_eq!(human_time(0.4), "0s");
        assert_eq!(human_time(65.0), "1m 05s");
        assert_eq!(human_time(3660.0), "1h 01m");
        assert_eq!(human_cost(20.05), "20,05 €");
        let mut tally = Tally::default();
        tally.add_secs(3600.0);
        assert!((tally.cost() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn los_tokens_se_estiman_por_caracteres() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("1234"), 1);
        assert_eq!(estimate_tokens("12345"), 2);
        assert_eq!(human_tokens(999), "999");
        assert_eq!(human_tokens(1500), "1.5k");
    }

    #[test]
    fn el_proyecto_acumula_y_se_guarda() {
        let ws = crate::workspace_for_tests("tui-stats");
        let mut stats = Stats::open(ws.root());
        assert_eq!(
            stats.select("obra"),
            "proyecto: obra · acumulado 0s · 0,00 €"
        );
        stats.add_text("12345678");
        stats.save().expect("guarda los totales");

        let again = Stats::open(ws.root());
        assert_eq!(again.projects["obra"].tokens, 2);
        // El proyecto activo no se guarda: se elige al arrancar.
        assert!(again.project.is_none());
        assert!(again.report().contains("obra"));
    }

    #[test]
    fn sin_proyecto_solo_cuenta_la_sesion() {
        let mut stats = Stats::default();
        stats.add_text("12345678");
        assert_eq!(stats.session.tokens, 2);
        assert!(stats.projects.is_empty());
        assert!(stats.rows().iter().any(|(_, v)| v == "(ninguno)"));
    }
}
