//! REPL interactivo: comandos de sesión y turnos normales.
//!
//! `/provider` y `/model` cambian el backend en caliente (los subagentes
//! nuevos lo heredan) y se guardan en `.agent/session.json` para el próximo
//! arranque. `/code` recarga las reglas del proyecto.

use std::io::{self, IsTerminal, Write};
use std::sync::Arc;

use anyhow::Result;

use crate::agent::Agent;
use crate::daemon_lock::DaemonLock;
use crate::memory;
use crate::models;
use crate::orchestra::Orchestra;
use crate::rules;
use crate::switching;

pub fn run(
    agent: &mut Agent,
    orchestra: &Arc<Orchestra>,
    initial_model: &str,
    goal_attempts: usize,
) -> Result<()> {
    println!(
        "\n› escribe tu petición ({}) · /help para comandos · herramientas: {}",
        initial_model,
        agent.tools().join(", ")
    );
    if !io::stdin().is_terminal() {
        eprintln!(
            "aviso: stdin no es un terminal; este REPL no recibirá tareas interactivas.\n\
             Pasa la petición como argumento (`agente \"tarea\"`), usa `--goal \"objetivo\"`\n\
             o ejecútalo desde una terminal. `/exit` para salir."
        );
    }
    let mut active_model = initial_model.to_string();
    loop {
        print!("› ");
        io::stdout().flush()?;
        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "/provider" {
            let backend = orchestra.backend();
            println!(
                "proveedor activo: {} · {} · modelo {}",
                backend.label(),
                backend.url,
                active_model
            );
            continue;
        }
        if let Some(rest) = line.strip_prefix("/provider ") {
            active_model = switching::command(agent, orchestra, rest.trim(), &active_model);
            continue;
        }
        if line == "/code" || line == "/codigo" || line.starts_with("/code ") {
            code_mode(agent, orchestra, line);
            continue;
        }
        if let Some(goal) = line.strip_prefix("/goal ") {
            match DaemonLock::acquire(orchestra.workspace.root()) {
                Ok(_goal_lock) => {
                    if let Err(err) = orchestra.goal.recover_interrupted() {
                        eprintln!("error: {err:#}");
                        continue;
                    }
                    match agent.pursue(goal.trim(), goal_attempts) {
                        Ok(answer) => println!("\n{answer}\n"),
                        Err(err) => eprintln!("error: {err:#}"),
                    }
                }
                Err(err) => eprintln!("error: {err:#}"),
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("/goal-resolve ") {
            resolve_operation(orchestra, rest);
            continue;
        }
        if let Some(name) = line.strip_prefix("/model ") {
            active_model = switching::model(agent, orchestra, name.trim(), &active_model);
            continue;
        }
        match line {
            "/exit" | "/quit" | "/salir" => break,
            "/help" | "/ayuda" => println!("{}", crate::cli::USAGE),
            "/new" | "/nuevo" => {
                agent.reset();
                orchestra.signals.reset_session();
                println!("historial limpio");
            }
            "/info" => println!("{}", crate::info::block(orchestra)),
            "/models" | "/modelos" => print_models(orchestra),
            "/memory" | "/memoria" => match orchestra.memory.lock() {
                Ok(memory) => {
                    for entry in memory.list(None, 20) {
                        println!(
                            "  {} [{}·v{}] {}",
                            entry.id,
                            entry.kind,
                            entry.version,
                            memory::truncate(&entry.text, 90)
                        );
                    }
                }
                Err(_) => eprintln!("memoria no disponible"),
            },
            "/improve" | "/mejorar" => {
                if let Err(err) = agent.improve() {
                    eprintln!("error: {err:#}");
                }
            }
            other => match agent.run(other) {
                Ok(answer) => println!("\n{answer}\n"),
                Err(err) => eprintln!("error: {err:#}"),
            },
        }
    }
    Ok(())
}

/// `/code [on|off]`: recarga las reglas del proyecto y activa el recordatorio.
fn code_mode(agent: &mut Agent, orchestra: &Arc<Orchestra>, line: &str) {
    let arg = line.split_once(' ').map(|(_, v)| v.trim()).unwrap_or("");
    match arg {
        "off" | "no" | "0" => {
            agent.set_code_mode(false);
            println!("modo código desactivado");
        }
        "" | "on" | "sí" | "si" | "1" => {
            match rules::load(orchestra.workspace.root()) {
                Some(loaded) => {
                    println!("reglas de proyecto: {}", loaded.summary());
                    agent.set_project_rules(Some(loaded.block));
                }
                None => {
                    eprintln!("aviso: no hay AGENTS.md ni .agent/rules.md en el workspace")
                }
            }
            agent.set_code_mode(true);
            println!("modo código activo: aplica las reglas del proyecto al generar código");
        }
        other => eprintln!("uso: /code [on|off] (recibido: {other})"),
    }
}

fn resolve_operation(orchestra: &Arc<Orchestra>, rest: &str) {
    let mut parts = rest.splitn(3, ' ');
    let id = parts.next().unwrap_or("").trim();
    let outcome = parts.next().unwrap_or("").trim();
    let evidence = parts.next().unwrap_or("").trim();
    if id.is_empty() || evidence.is_empty() || !matches!(outcome, "applied" | "not-applied") {
        eprintln!("uso: /goal-resolve <id> <applied|not-applied> <evidencia>");
        return;
    }
    match DaemonLock::acquire(orchestra.workspace.root()) {
        Ok(_goal_lock) => {
            let result = orchestra.goal.recover_interrupted().and_then(|_| {
                orchestra
                    .goal
                    .resolve_operation(id, outcome == "applied", evidence)
            });
            match result {
                Ok(()) => println!("operación {id} reconciliada: {outcome}"),
                Err(err) => eprintln!("error: {err:#}"),
            }
        }
        Err(err) => eprintln!("error: {err:#}"),
    }
}

fn print_models(orchestra: &Arc<Orchestra>) {
    let backend = orchestra.backend();
    let catalog = orchestra.models();
    if catalog.is_empty() {
        println!("  sin modelos: {} no anuncia ninguno", backend.url);
    }
    for model in &catalog {
        println!("  {}", models::describe(model));
    }
}
