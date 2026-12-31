//! Dibujo del TUI en tres ventanas: **Conversación** (historial con scroll),
//! **Entrada** (texto con cursor) y **Recursos** (MCP, skills y agenda), más
//! cabecera, franja de actividad y overlay `/log`.
//!
//! El historial se pinta a mano (una línea por fila, con wrap propio) para que
//! el scroll sea determinista y fácil de probar; el resto usa widgets.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Widget};

mod lines;

use self::lines::{chat_rows, truncate};
use crate::tui::state::{App, Entry};

/// Pista de teclas siempre visible bajo la entrada.
const HINT: &str = "Enter envía · PgUp/PgDn desplazan · Ctrl+B panel · Ctrl+R \
                    recursos · /help comandos · /proyecto · /music · /log · \
                    Ctrl+C sale";

/// Ancho del panel de recursos, y ancho mínimo para mostrarlo.
const PANEL_WIDTH: u16 = 38;
const PANEL_MIN_TOTAL: u16 = 92;

/// Borde naranja de la conversación.
pub const CHAT_BORDER: Color = Color::Rgb(255, 153, 0);
/// Borde verde de la entrada.
pub const INPUT_BORDER: Color = Color::Rgb(0, 200, 83);
/// Borde azul de la columna de recursos.
pub const PANEL_BORDER: Color = Color::Rgb(30, 120, 255);
/// Borde violeta del recuadro del subagente activo.
pub const ACTIVE_BORDER: Color = Color::Rgb(190, 80, 255);

/// Altura mínima para mostrar el recuadro del subagente activo.
const ACTIVE_MIN_HEIGHT: u16 = 15;

/// Zonas del frame, ya repartidas.
struct Zones {
    header: Rect,
    chat: Rect,
    panel: Option<Rect>,
    status: Rect,
    active: Option<Rect>,
    input: Rect,
    hint: Rect,
}

fn zones(area: Rect, show_panel: bool) -> Zones {
    let wide = area.height >= ACTIVE_MIN_HEIGHT;
    let rows = if wide {
        Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(area)
    } else {
        Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(area)
    };
    let body = rows[1];
    let (chat, panel) = if show_panel && body.width >= PANEL_MIN_TOTAL {
        let cols =
            Layout::horizontal([Constraint::Min(20), Constraint::Length(PANEL_WIDTH)]).split(body);
        (cols[0], Some(cols[1]))
    } else {
        (body, None)
    };
    let (active, input, hint) = if wide {
        (Some(rows[3]), rows[4], rows[5])
    } else {
        (None, rows[3], rows[4])
    };
    Zones {
        header: rows[0],
        chat,
        panel,
        status: rows[2],
        active,
        input,
        hint,
    }
}

/// Interiores de la zona de conversación: lo que el scroll puede mostrar.
pub fn chat_inner(area: Rect, show_panel: bool) -> Rect {
    inset(zones(area, show_panel).chat)
}

/// Área interior de un bloque con borde de 1 celda.
fn inset(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

/// Estilo de la cabecera (fondo oscuro, texto claro).
const HEADER_STYLE: Style = Style::new().fg(Color::White).bg(Color::DarkGray);

/// Estilo de la franja de actividad.
const STATUS_STYLE: Style = Style::new().fg(Color::Gray).bg(Color::Black);

/// Estilo de la pista de teclas.
const HINT_STYLE: Style = Style::new().fg(Color::DarkGray);

/// Dibuja un frame entero del TUI en `buf` ocupando `area`.
pub fn render(app: &App, area: Rect, buf: &mut Buffer) {
    let zones = zones(area, app.show_panel);

    render_header(app, zones.header, buf);
    render_chat(app, zones.chat, buf);
    if let Some(panel) = zones.panel {
        app.panel.render(panel, &app.stats, buf);
    }
    render_status(app, zones.status, buf);
    if let Some(active) = zones.active {
        render_active(app, active, buf);
    }
    render_input(app, zones.input, buf);
    render_hint(zones.hint, buf);
    if let Some(lines) = &app.log {
        render_log(lines, zones.chat, buf);
    }
}

/// Número de líneas del historial a un ancho dado (para el clamp del scroll).
pub fn line_count(entries: &[Entry], width: usize) -> usize {
    chat_rows(entries, width).len()
}

fn render_header(app: &App, area: Rect, buf: &mut Buffer) {
    let left = format!(" {} · {} ", app.backend_label, app.model);
    let busy = if app.busy() { " trabajando… " } else { "" };
    let pad = (area.width as usize).saturating_sub(left.chars().count() + busy.chars().count());
    let line = Line::from(vec![
        Span::styled(left, HEADER_STYLE),
        Span::raw(" ".repeat(pad)),
        Span::styled(busy, HEADER_STYLE),
    ]);
    Paragraph::new(line).style(HEADER_STYLE).render(area, buf);
}

fn render_chat(app: &App, area: Rect, buf: &mut Buffer) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Conversación ")
        .border_style(Style::default().fg(CHAT_BORDER));
    let inner = block.inner(area);
    block.render(area, buf);
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let width = inner.width as usize;
    let rows = chat_rows(&app.entries, width);
    // Ventana visible: anclada al final salvo que el usuario haya subido.
    let start = rows
        .len()
        .saturating_sub(inner.height as usize)
        .saturating_sub(app.scroll);
    for (offset, row) in rows
        .iter()
        .skip(start)
        .take(inner.height as usize)
        .enumerate()
    {
        let y = inner.y + offset as u16;
        for (x, ch) in (inner.x..).zip(row.text.chars().take(width)) {
            let cell = &mut buf[(x, y)];
            cell.set_symbol(&ch.to_string());
            cell.set_style(row.style);
        }
    }
}

fn render_status(app: &App, area: Rect, buf: &mut Buffer) {
    let text = truncate(&app.activity, area.width as usize);
    Paragraph::new(Line::from(text))
        .style(STATUS_STYLE)
        .render(area, buf);
}

/// Recuadro entre conversación y entrada con lo que hace el subagente activo.
fn render_active(app: &App, area: Rect, buf: &mut Buffer) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Subagente activo ")
        .border_style(Style::default().fg(ACTIVE_BORDER));
    let inner = block.inner(area);
    block.render(area, buf);
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let width = inner.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    if app.panel.active.is_empty() {
        lines.push(Line::from("sin subagente activo").style(Style::default().fg(Color::DarkGray)));
    } else {
        for item in app.panel.active.iter().take(inner.height as usize) {
            lines.push(
                Line::from(truncate(item, width)).style(Style::default().fg(Color::Yellow)),
            );
        }
    }
    if (lines.len() as u16) < inner.height && !app.activity.is_empty() {
        let label = "última: ";
        let rest = width.saturating_sub(label.chars().count());
        lines.push(Line::from(vec![
            Span::styled(label, Style::default().fg(Color::DarkGray)),
            Span::raw(truncate(&app.activity, rest)),
        ]));
    }
    Paragraph::new(lines).render(inner, buf);
}

fn render_input(app: &App, area: Rect, buf: &mut Buffer) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Entrada ")
        .border_style(Style::default().fg(INPUT_BORDER));
    let inner = block.inner(area);
    block.render(area, buf);
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let text = input_display(app);
    let line = Line::from(vec![
        Span::styled("› ", Style::default().fg(INPUT_BORDER)),
        Span::raw(truncate(&text, inner.width.saturating_sub(2) as usize)),
    ]);
    Paragraph::new(line).render(inner, buf);
}

fn render_hint(area: Rect, buf: &mut Buffer) {
    let text = truncate(HINT, area.width as usize);
    Paragraph::new(Line::from(text))
        .style(HINT_STYLE)
        .render(area, buf);
}

/// Overlay `/log`: bloque con borde y las líneas más recientes.
fn render_log(lines: &[String], area: Rect, buf: &mut Buffer) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" actividad reciente · Esc cerrar ")
        .style(Style::default().bg(Color::Black));
    let inner = block.inner(area);
    block.render(area, buf);
    if inner.height == 0 {
        return;
    }
    let width = inner.width as usize;
    let content: Vec<Line> = lines
        .iter()
        .rev()
        .take(inner.height as usize)
        .rev()
        .map(|line| Line::from(truncate(line, width)))
        .collect();
    Paragraph::new(content).render(inner, buf);
}

/// Texto de la entrada con el cursor marcado como bloque bajo la posición.
fn input_display(app: &App) -> String {
    let chars: Vec<char> = app.input.text().chars().collect();
    let cursor = app.input.cursor().min(chars.len());
    let mut out: Vec<char> = Vec::with_capacity(chars.len() + 1);
    out.extend_from_slice(&chars[..cursor]);
    out.push('█');
    out.extend_from_slice(&chars[cursor..]);
    out.into_iter().collect()
}

#[cfg(test)]
mod tests;
