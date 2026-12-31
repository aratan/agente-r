//! Panel de recursos del TUI: qué servidores MCP hay cargados, qué skills
//! existen, cuántas tareas tiene la agenda y el estado en vivo de las tareas
//! delegadas (`pendiente`, `en_curso`, `terminada`, `fallida`). Lo de disco se
//! recollecta a petición (Ctrl+R); las señales se actualizan en cada frame.

use std::path::Path;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Widget};

use crate::scheduler::{self, Scheduler};
use crate::signals::Signal;
use crate::tui::stats::Stats;

mod tasks;

/// Grupos de datos a pintar: título y líneas.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub groups: Vec<(String, Vec<String>)>,
    /// Agentes configurados en `.agent/agents` (leídos al recolectar).
    pub agents: Vec<String>,
    /// Líneas de la tarea activa para el recuadro «Subagente activo».
    pub active: Vec<String>,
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
            agents: tasks::configured(root),
            active: Vec::new(),
        }
    }

    /// Actualiza el grupo «Tareas» con el último estado visible de cada tarea
    /// (`pendiente`, `en_curso`, `terminada` o `fallida`).
    pub fn set_signals(&mut self, signals: &[Signal]) {
        let mut latest: Vec<(&str, &Signal)> = Vec::new();
        for signal in signals {
            if let Some(entry) = latest.iter_mut().find(|(task, _)| *task == signal.task) {
                entry.1 = signal;
            } else {
                latest.push((&signal.task, signal));
            }
        }
        let items = latest
            .into_iter()
            .map(|(task, signal)| format!("{task} · {}: {}", signal.to, signal.state.as_str()))
            .collect();
        self.active = tasks::active_items(signals);
        let agents = tasks::agent_items(&self.agents, signals);
        self.groups.retain(|(title, _)| title != "Tareas" && title != "Agentes");
        self.groups.push(("Agentes".to_string(), agents));
        self.groups.push(("Tareas".to_string(), items));
    }

    /// Dibuja el bloque con borde y todas las líneas que quepan: primero los
    /// contadores de la sesión y después los grupos de recursos.
    pub fn render(&self, area: Rect, stats: &Stats, buf: &mut Buffer) {
        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Recursos y tareas · Ctrl+B ")
            .border_style(Style::default().fg(crate::tui::render::PANEL_BORDER));
        let inner = block.inner(area);
        block.render(area, buf);
        if inner.height == 0 || inner.width == 0 {
            return;
        }
        let width = inner.width as usize;
        let mut lines: Vec<Line> = vec![head("Sesión")];
        for (label, value) in stats.rows() {
            lines.push(Line::from(vec![
                Span::styled(format!("  {label}: "), Style::default().fg(Color::Gray)),
                Span::styled(
                    truncate(&value, width.saturating_sub(label.len() + 4)),
                    Style::default().fg(Color::White),
                ),
            ]));
        }
        lines.push(Line::from(""));
        for (title, items) in &self.groups {
            lines.push(head(&format!("{title} ({})", items.len())));
            if items.is_empty() {
                lines.push(
                    Line::from("  (ninguno)".to_string())
                        .style(Style::default().fg(Color::DarkGray)),
                );
            }
            for item in items {
                lines.push(
                    Line::from(truncate(&format!("  {item}"), width)).style(item_style(item))
                );
            }
        }
        Paragraph::new(lines).render(inner, buf);
    }
}

/// Título de grupo en cian y negrita.
fn head(text: &str) -> Line<'static> {
    Line::from(text.to_string()).style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )
}

fn truncate(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

/// Color por estado: en curso amarillo, terminada verde, fallida roja.
fn item_style(item: &str) -> Style {
    let color = if item.contains("en_curso") {
        Color::Yellow
    } else if item.contains("terminada") {
        Color::Green
    } else if item.contains("fallida") {
        Color::Red
    } else if item.contains("inactivo") {
        Color::DarkGray
    } else {
        Color::White
    };
    Style::default().fg(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_signals_muestra_el_ultimo_estado_por_tarea() {
        let mut snapshot = Snapshot::default();
        let make =
            |task: &str, to: &str, state: crate::signals::SignalState, message: &str| Signal {
                seq: 0,
                task: task.to_string(),
                from: "coordinador".to_string(),
                to: to.to_string(),
                state,
                message: message.to_string(),
            };
        let list = vec![
            make(
                "t1",
                "implementer",
                crate::signals::SignalState::Pending,
                "tarea",
            ),
            make(
                "t1",
                "implementer",
                crate::signals::SignalState::Running,
                "empieza",
            ),
            make("t2", "reviewer", crate::signals::SignalState::Done, "ok"),
        ];
        snapshot.set_signals(&list);
        let tasks = &snapshot.groups.last().expect("grupo Tareas").1;
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0], "t1 · implementer: en_curso");
        assert_eq!(tasks[1], "t2 · reviewer: terminada");
        snapshot.set_signals(&[]);
        assert!(snapshot.groups.last().expect("grupo Tareas").1.is_empty());
    }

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
