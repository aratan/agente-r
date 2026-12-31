//! Pruebas de dibujo con el backend de prueba de ratatui: deterministas y sin
//! TTY. Comprueban lo que se observa en la pantalla, no el estado interno.

use super::*;
use crate::tui::state::Entry;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn draw(app: &App, w: u16, h: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("backend de prueba");
    let frame = terminal
        .draw(|f| render(app, f.area(), f.buffer_mut()))
        .expect("dibujar");
    let buffer = frame.buffer;
    (0..h)
        .map(|y| {
            let mut row = String::new();
            for x in 0..w {
                row.push_str(buffer[(x, y)].symbol());
            }
            row.trim_end().to_string()
        })
        .collect()
}

#[test]
fn la_cabecera_muestra_backend_y_modelo() {
    let app = App::new("ollama", "llama3.2");
    let rows = draw(&app, 60, 10);
    assert!(rows[0].contains("ollama · llama3.2"), "{}", rows[0]);
    // Sin trabajo en vuelo no hay indicador de ocupado.
    assert!(!rows[0].contains("trabajando"));
}

#[test]
fn el_indicador_de_ocupado_aparece_al_trabajar() {
    let mut app = App::new("ollama", "llama3.2");
    app.pending = 1;
    let rows = draw(&app, 60, 10);
    assert!(rows[0].contains("trabajando…"), "{}", rows[0]);
}

#[test]
fn el_historial_muestra_las_entradas_con_papel() {
    let mut app = App::new("ollama", "llama3");
    app.push(Entry::user("hola mundo"));
    app.push(Entry::assistant("saludo cordial"));
    app.push(Entry::error("algo falló"));
    let rows = draw(&app, 60, 14);
    let joined = rows.join("\n");
    assert!(joined.contains("hola mundo"), "{joined}");
    assert!(joined.contains("saludo cordial"), "{joined}");
    assert!(joined.contains("algo falló"), "{joined}");
}

#[test]
fn el_texto_largo_se_envuelve_sin_perder_caracteres() {
    let mut app = App::new("ollama", "llama3");
    let largo = "palabra ".repeat(30);
    app.push(Entry::assistant(largo.clone()));
    let rows = draw(&app, 20, 20);
    let joined = rows.join("");
    let sin_espacios: String = joined.chars().filter(|c| *c != ' ').collect();
    // Todas las palabras siguen visibles, repartidas en varias líneas.
    for palabra in largo.split_whitespace() {
        assert!(sin_espacios.contains(&palabra.to_string()));
    }
}

#[test]
fn el_scroll_muestra_el_final_y_puede_subir() {
    let mut app = App::new("ollama", "llama3");
    for i in 0..20 {
        app.push(Entry::user(format!("entrada {i}")));
    }
    // Pegado al final: se ve la última, no la primera.
    let rows = draw(&app, 40, 10);
    let joined = rows.join("\n");
    assert!(joined.contains("entrada 19"));
    assert!(!joined.contains("entrada 0"), "{joined}");
    // Subiendo hasta el principio aparece la primera (con borde, caben 2 líneas).
    app.scroll = 18;
    let rows = draw(&app, 40, 10);
    assert!(rows.join("\n").contains("entrada 0"), "{}", rows.join("\n"));
}

#[test]
fn la_entrada_muestra_texto_y_cursor() {
    let mut app = App::new("ollama", "llama3");
    for ch in "hola".chars() {
        app.input.insert(ch);
    }
    app.input.home();
    let rows = draw(&app, 40, 10);
    assert!(
        rows[rows.len() - 4].contains("Entrada"),
        "{}",
        rows[rows.len() - 4]
    );
    let input_row = rows[rows.len() - 3].trim_end();
    assert!(input_row.contains("› "), "{input_row}");
    assert!(input_row.contains('█'), "{input_row}");
    // El cursor al inicio marca antes de la primera letra.
    assert!(input_row.contains("█hola"), "{input_row}");
}

#[test]
fn la_franja_de_estado_muestra_la_ultima_actividad() {
    let mut app = App::new("ollama", "llama3");
    app.activity = "💭 pensando en la respuesta".to_string();
    let rows = draw(&app, 50, 10);
    let status_row = rows[rows.len() - 5].trim_end();
    assert!(status_row.contains("pensando"), "{status_row}");
}

#[test]
fn el_panel_de_recursos_muestra_mcp_y_skills() {
    let mut app = App::new("ollama", "llama3");
    app.panel.groups = vec![
        ("MCP".to_string(), vec!["shell · http".to_string()]),
        ("Skills".to_string(), vec!["revisar_pr".to_string()]),
    ];
    let rows = draw(&app, 110, 24);
    let joined = rows.join("\n");
    assert!(joined.contains("Recursos"), "{joined}");
    assert!(joined.contains("shell · http"), "{joined}");
    assert!(joined.contains("revisar_pr"), "{joined}");
    // Con Ctrl+B (show_panel=false) el panel desaparece.
    app.show_panel = false;
    assert!(!draw(&app, 110, 24).join("\n").contains("shell · http"));
}

#[test]
fn cada_ventana_tiene_su_color_de_borde() {
    let app = App::new("ollama", "llama3");
    let mut terminal = Terminal::new(TestBackend::new(120, 16)).expect("backend de prueba");
    let frame = terminal
        .draw(|f| render(&app, f.area(), f.buffer_mut()))
        .expect("dibujar");
    let buffer = frame.buffer;
    // Esquina superior izquierda de cada bloque.
    assert_eq!(buffer[(0, 1)].fg, CHAT_BORDER);
    assert_eq!(buffer[(0, 9)].fg, ACTIVE_BORDER);
    assert_eq!(buffer[(0, 12)].fg, INPUT_BORDER);
    assert_eq!(buffer[(82, 1)].fg, PANEL_BORDER);
}

#[test]
fn el_recuadro_muestra_el_subagente_activo() {
    let mut app = App::new("ollama", "llama3");
    app.panel.active = vec![
        "t1 · implementer · en_curso · arreglar el login".to_string(),
    ];
    app.activity = "⚙ fs_read src/login.rs".to_string();
    let rows = draw(&app, 120, 16);
    let joined = rows.join("\n");
    assert!(joined.contains("Subagente activo"), "{joined}");
    assert!(joined.contains("implementer"), "{joined}");
    assert!(joined.contains("arreglar el login"), "{joined}");
    assert!(joined.contains("fs_read"), "{joined}");
    // Sin subagente activo se dice explícitamente.
    app.panel.active.clear();
    assert!(draw(&app, 120, 16).join("\n").contains("sin subagente activo"));
}

#[test]
fn la_columna_derecha_muestra_tokens_tiempo_y_sueldo() {
    let mut app = App::new("ollama", "llama3");
    app.stats.session.add_secs(3600.0);
    app.stats.session.add_tokens(1500);
    let rows = draw(&app, 120, 16);
    let joined = rows.join("\n");
    assert!(joined.contains("Tokens: 1.5k"), "{joined}");
    assert!(joined.contains("Tiempo: 1h 00m"), "{joined}");
    assert!(joined.contains("Sueldo: 100,00 €"), "{joined}");
}

#[test]
fn el_overlay_de_log_lista_las_lineas() {
    let mut app = App::new("ollama", "llama3");
    app.log = Some(vec![
        "primera línea".to_string(),
        "segunda línea".to_string(),
        "tercera línea".to_string(),
    ]);
    let rows = draw(&app, 60, 14);
    let joined = rows.join("\n");
    assert!(joined.contains("primera línea"), "{joined}");
    assert!(joined.contains("tercera línea"), "{joined}");
    assert!(joined.contains("Esc cerrar"), "{joined}");
}

#[test]
fn el_proyecto_activo_aparece_en_la_columna() {
    let mut app = App::new("ollama", "llama3");
    app.stats.select("obra");
    app.stats.session.add_secs(1800.0);
    app.stats.session.add_tokens(10);
    assert!(
        app.stats.select("obra").contains("obra"),
        "el aviso nombra el proyecto"
    );
    let rows = draw(&app, 120, 18);
    let joined = rows.join("\n");
    assert!(joined.contains("Proyecto: obra"), "{joined}");
    // El total del proyecto se cuenta aparte del de la sesión.
    assert!(joined.contains("Total proy."), "{joined}");
}

#[test]
fn el_wrap_recorta_las_palabras_muy_largas() {
    let wrapped = lines::wrap("aaaaaaaaaa", 3);
    assert_eq!(wrapped, vec!["aaa", "aaa", "aaa", "a"]);
    // Con texto más corto que el ancho, una sola línea.
    assert_eq!(lines::wrap("hola", 10), vec!["hola"]);
    // Texto vacío: sin líneas.
    assert!(lines::wrap("", 10).is_empty());
}
