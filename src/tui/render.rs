//! Dibujo del TUI en tres ventanas: **Conversación** (historial con scroll),
//! **Entrada** (texto con cursor) y **Recursos** (MCP, skills y agenda), más
//! cabecera, franja de actividad y overlay `/log`.
//!
//! El historial se pinta a mano (una línea por fila, con wrap propio) para que
//! el scroll sea determinista y fácil de probar; el resto usa widgets.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Widget};

use crate::tui::state::{App, Entry, Role};

/// Pista de teclas siempre visible bajo la entrada.
const HINT: &str = "Enter envía · PgUp/PgDn desplazan · Ctrl+W borra palabra \
                    · Ctrl+U limpia · Ctrl+B panel · Ctrl+R refresca recursos \
                    · /log actividad · Ctrl+C sale";

/// Ancho del panel de recursos, y ancho mínimo para mostrarlo.
const PANEL_WIDTH: u16 = 34;
const PANEL_MIN_TOTAL: u16 = 88;

/// Zonas del frame, ya repartidas.
struct Zones {
    header: Rect,
    chat: Rect,
    panel: Option<Rect>,
    status: Rect,
    input: Rect,
    hint: Rect,
}

fn zones(area: Rect, show_panel: bool) -> Zones {
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(1),
    ])
    .split(area);
    let body = rows[1];
    let (chat, panel) = if show_panel && body.width >= PANEL_MIN_TOTAL {
        let cols =
            Layout::horizontal([Constraint::Min(20), Constraint::Length(PANEL_WIDTH)]).split(body);
        (cols[0], Some(cols[1]))
    } else {
        (body, None)
    };
    Zones {
        header: rows[0],
        chat,
        panel,
        status: rows[2],
        input: rows[3],
        hint: rows[4],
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
        app.panel.render(panel, buf);
    }
    render_status(app, zones.status, buf);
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

/// Línea del historial ya preparada: texto pintado y su estilo.
struct Row {
    text: String,
    style: Style,
}

fn render_chat(app: &App, area: Rect, buf: &mut Buffer) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Conversación ")
        .border_style(Style::default().fg(Color::DarkGray));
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
        let mut x = inner.x;
        for ch in row.text.chars().take(width) {
            let cell = &mut buf[(x, y)];
            cell.set_symbol(&ch.to_string());
            cell.set_style(row.style);
            x += 1;
        }
    }
}

fn render_status(app: &App, area: Rect, buf: &mut Buffer) {
    let text = truncate(&app.activity, area.width as usize);
    Paragraph::new(Line::from(text))
        .style(STATUS_STYLE)
        .render(area, buf);
}

fn render_input(app: &App, area: Rect, buf: &mut Buffer) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Entrada ")
        .border_style(Style::default().fg(Color::Blue));
    let inner = block.inner(area);
    block.render(area, buf);
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let text = input_display(app);
    let line = Line::from(vec![
        Span::styled("› ", Style::default().fg(Color::Blue)),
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

/// Envuelve `text` en líneas de como máximo `width` caracteres.
fn wrap(text: &str, width: usize) -> Vec<String> {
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

/// Convierte el historial en líneas pintadas con su prefijo y estilo.
fn chat_rows(entries: &[Entry], width: usize) -> Vec<Row> {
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

/// Recorta a `width` caracteres; lo que sobre se descarta sin marcar.
fn truncate(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

#[cfg(test)]
mod tests;
