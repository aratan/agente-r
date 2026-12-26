//! Panel de recursos del TUI: qué servidores MCP hay cargados, qué skills
//! existen y cuántas tareas tiene la agenda. Se recollecta a petición
//! (Ctrl+R) para no leer disco en cada frame.

use std::path::Path;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph, Widget};

use crate::scheduler::{self, Scheduler};

/// Grupos de datos a pintar: título y líneas.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub groups: Vec<(String, Vec<String>)>,
}

impl Snapshot {
    /// Lee MCP, skills y agenda desde el disco (barato, solo a petición).
    pub fn collect(root: &Path) -> Self {
        let mcp = match crate::mcp::servers(root) {
            Ok(all) => all
                .into_iter()
                .map(|(name, spec)| format!("{name} · {}", spec.kind()))
                .collect(),
            Err(_) => vec!["(mcp.json inválido)".to_string()],
        };
        let skills = crate::ext::list_skills(root)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let tasks = Scheduler::open(scheduler::schedule_path(root))
            .map(|sched| sched.tasks().len())
            .unwrap_or(0);
        Self {
            groups: vec![
                ("MCP".to_string(), mcp),
                ("Skills".to_string(), skills),
                ("Agenda".to_string(), vec![format!("{tasks} tarea(s)")]),
            ],
        }
    }

    /// Dibuja el bloque con borde y todas las líneas que quepan.
    pub fn render(&self, area: Rect, buf: &mut Buffer) {
        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Recursos · Ctrl+B ")
            .border_style(Style::default().fg(Color::DarkGray));
        let inner = block.inner(area);
        block.render(area, buf);
        if inner.height == 0 || inner.width == 0 {
            return;
        }
        let width = inner.width as usize;
        let mut lines: Vec<Line> = Vec::new();
        for (title, items) in &self.groups {
            let head = format!("{title} ({})", items.len());
            lines.push(
                Line::from(head).style(
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
            );
            if items.is_empty() {
                lines.push(
                    Line::from("  (ninguno)".to_string())
                        .style(Style::default().fg(Color::DarkGray)),
                );
            }
            for item in items {
                lines.push(Line::from(truncate(&format!("  {item}"), width)));
            }
        }
        Paragraph::new(lines).render(inner, buf);
    }
}

fn truncate(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_lee_mcp_skills_y_agenda() {
        let ws = crate::workspace_for_tests("tui-panel");
        let root = ws.root();
        std::fs::create_dir_all(crate::ext::skills_dir(root)).unwrap();
        std::fs::write(
            crate::ext::skills_dir(root).join("revisar.md"),
            "when: revisar un pull request\n\n1. leer el diff\n",
        )
        .unwrap();
        crate::mcp::save(
            root,
            "shell",
            &crate::mcp::ServerSpec {
                url: Some("http://127.0.0.1:1/mcp".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

        let snapshot = Snapshot::collect(root);
        let mcp = &snapshot.groups[0].1;
        let skills = &snapshot.groups[1].1;
        assert!(mcp.iter().any(|line| line == "shell · http"), "{mcp:?}");
        assert!(skills.iter().any(|name| name == "revisar"), "{skills:?}");
        assert_eq!(snapshot.groups[2].1, vec!["0 tarea(s)".to_string()]);
    }
}
