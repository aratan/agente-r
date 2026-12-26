//! Líneas del historial: envolver texto y convertirlo en filas pintadas.
//!
//! Se separa del dibujo para que el scroll y el wrap se prueben solos.

use ratatui::style::{Color, Modifier, Style};

use crate::tui::state::{Entry, Role};

/// Línea del historial ya preparada: texto pintado y su estilo.
pub struct Row {
    pub text: String,
    pub style: Style,
}

/// Convierte el historial en líneas pintadas con su prefijo y estilo.
pub fn chat_rows(entries: &[Entry], width: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    for entry in entries {
        let (prefix, style) = match entry.role {
            Role::User => (
                "› ",
                Style::default()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
            ),
            Role::Assistant => ("", Style::default()),
            Role::Error => ("✗ ", Style::default().fg(Color::Red)),
            Role::System => ("ℹ ", Style::default().fg(Color::Cyan)),
        };
        let indent = " ".repeat(prefix.chars().count());
        let content_width = width.saturating_sub(prefix.chars().count()).max(1);
        for (i, line) in wrap(&entry.text, content_width).iter().enumerate() {
            let text = if i == 0 {
                format!("{prefix}{line}")
            } else {
                format!("{indent}{line}")
            };
            rows.push(Row {
                text,
                style: style.clone(),
            });
        }
    }
    rows
}

/// Envuelve `text` en líneas de como máximo `width` caracteres.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let mut chunk: String = word.to_string();
        // Palabras más largas que la línea: se trocean a la fuerza.
        while chunk.chars().count() > width {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let head: String = chunk.chars().take(width).collect();
            chunk = chunk.chars().skip(width).collect();
            lines.push(head);
        }
        if current.is_empty() {
            current = chunk;
        } else if current.chars().count() + 1 + chunk.chars().count() <= width {
            current.push(' ');
            current.push_str(&chunk);
        } else {
            lines.push(std::mem::take(&mut current));
            current = chunk;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Recorta a `width` caracteres; lo que sobre se descarta sin marcar.
pub fn truncate(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}
