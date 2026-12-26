//! Clasificación de líneas de texto en comandos del TUI.
//!
//! Función pura: el hilo principal la usa para decidir qué hacer con lo que
//! el usuario envió con Enter.

/// Comandos que entiende el TUI, clasificados desde una línea de texto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Petición normal para el agente (o vacío: no se envía).
    Turn(String),
    Help,
    Exit,
    New,
    Info,
    Models,
    Memory,
    Improve,
    /// `/code [on|off]`: argumento tras el comando ("" = sin argumento).
    Code(String),
    /// `/model <nombre>`: nombre pedido ("" = sin nombre).
    Model(String),
    /// `/provider ...`: resto tras el comando ("" = sin argumento).
    Provider(String),
    /// `/goal <texto>`: texto de la meta.
    Goal(String),
    /// Abre el overlay de actividad reciente.
    Log,
    /// `/proyecto <nombre>`: proyecto activo ("" = ver totales).
    Project(String),
    /// `/music <url|stop>`: música de fondo ("" = parar).
    Music(String),
    /// `/opciones` o `/max-steps 20`: clave y valor ("" = listar).
    Options(String),
    /// Comando no reconocido: se muestra el texto recibido.
    Unknown(String),
}

/// Alias reconocidos por el REPL (español e inglés), sin mayúsculas.
fn alias(word: &str) -> &str {
    match word.to_lowercase().as_str() {
        "salir" | "quit" | "exit" => "exit",
        "ayuda" | "help" => "help",
        "nuevo" | "new" => "new",
        "modelos" | "models" => "models",
        "memoria" | "memory" => "memory",
        "mejorar" | "improve" => "improve",
        "codigo" | "code" => "code",
        _ => word,
    }
}

/// Clasifica una línea ya sin espacios extremos en un [`Command`].
pub fn classify(line: &str) -> Command {
    let Some(rest) = line.strip_prefix('/') else {
        return Command::Turn(line.to_string());
    };
    let mut parts = rest.splitn(2, ' ');
    let head = alias(parts.next().unwrap_or(""));
    let arg = parts.next().unwrap_or("").trim().to_string();
    match head {
        "exit" => Command::Exit,
        "help" => Command::Help,
        "new" => Command::New,
        "info" => Command::Info,
        "models" => Command::Models,
        "memory" => Command::Memory,
        "improve" => Command::Improve,
        "code" => Command::Code(arg),
        "model" => Command::Model(arg),
        "provider" => Command::Provider(arg),
        "goal" => Command::Goal(arg),
        "log" => Command::Log,
        "proyecto" | "project" => Command::Project(arg),
        "musica" | "música" | "music" => Command::Music(arg),
        "opciones" | "options" => Command::Options(String::new()),
        // Cualquier clave de opción del binario: `/max-steps 20`.
        key if crate::options::KEYS.contains(&key) => Command::Options(if arg.is_empty() {
            key.to_string()
        } else {
            format!("{key} {arg}")
        }),
        other => Command::Unknown(format!("/{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clasca_comandos_conocidos_desconocidos_y_texto() {
        assert_eq!(classify("/exit"), Command::Exit);
        assert_eq!(classify("/salir"), Command::Exit);
        assert_eq!(classify("/ayuda"), Command::Help);
        assert_eq!(classify("/models"), Command::Models);
        assert_eq!(classify("/modelos"), Command::Models);
        assert_eq!(classify("/foo"), Command::Unknown("/foo".to_string()));
        assert_eq!(classify(""), Command::Turn(String::new()));
        assert_eq!(
            classify("hola mundo"),
            Command::Turn("hola mundo".to_string())
        );
    }

    #[test]
    fn clasca_comandos_con_argumento() {
        assert_eq!(
            classify("/model llama3"),
            Command::Model("llama3".to_string())
        );
        assert_eq!(classify("/model"), Command::Model(String::new()));
        assert_eq!(
            classify("/provider ollama http://x:11434 tok"),
            Command::Provider("ollama http://x:11434 tok".to_string())
        );
        assert_eq!(classify("/provider"), Command::Provider(String::new()));
        assert_eq!(classify("/code on"), Command::Code("on".to_string()));
        // /goal-resolve no existe en el TUI: comando completo desconocido.
        assert_eq!(
            classify("/goal-resolve x"),
            Command::Unknown("/goal-resolve".to_string())
        );
    }

    #[test]
    fn clasca_proyecto_musica_y_opciones() {
        assert_eq!(
            classify("/proyecto obra"),
            Command::Project("obra".to_string())
        );
        assert_eq!(
            classify("/music http://x/a.mp3"),
            Command::Music("http://x/a.mp3".to_string())
        );
        assert_eq!(classify("/opciones"), Command::Options(String::new()));
        assert_eq!(
            classify("/max-steps 20"),
            Command::Options("max-steps 20".to_string())
        );
        assert_eq!(
            classify("/reflect"),
            Command::Options("reflect".to_string())
        );
    }
}
