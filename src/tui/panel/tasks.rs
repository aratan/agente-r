//! Estado de agentes y tareas delegadas a partir de las señales: quién está
//! activo, qué hace y en qué estado quedó cada agente.

use crate::signals::{Signal, SignalState};

/// Última señal de cada tarea, conservando el orden de la primera aparición.
fn latest_by_task(signals: &[Signal]) -> Vec<&Signal> {
    let mut latest: Vec<&Signal> = Vec::new();
    for signal in signals {
        if let Some(entry) = latest.iter_mut().find(|s| s.task == signal.task) {
            *entry = signal;
        } else {
            latest.push(signal);
        }
    }
    latest
}

/// Nombres de agentes definidos en `.agent/agents`.
pub fn configured(root: &std::path::Path) -> Vec<String> {
    crate::agents::load(root)
        .into_iter()
        .map(|agent| agent.name)
        .collect()
}

/// Líneas «agente · estado (tarea)» para la columna derecha: los agentes
/// configurados más cualquiera que aparezca en las señales de la sesión.
pub fn agent_items(configured: &[String], signals: &[Signal]) -> Vec<String> {
    let mut names: Vec<String> = configured.to_vec();
    for signal in signals {
        if signal.to != "coordinador" && !names.contains(&signal.to) {
            names.push(signal.to.clone());
        }
    }
    names.sort();
    names.dedup();
    names
        .into_iter()
        .map(|name| {
            let last = signals.iter().rev().find(|signal| signal.to == name);
            match last {
                Some(signal) => format!("{name} · {} ({})", signal.state.as_str(), signal.task),
                None => format!("{name} · inactivo"),
            }
        })
        .collect()
}

/// Tareas en curso o pendientes: qué subagente está activo y qué hace.
/// Si hay alguna en curso, las pendientes no se muestran.
pub fn active_items(signals: &[Signal]) -> Vec<String> {
    let running = latest_by_task(signals)
        .into_iter()
        .any(|signal| signal.state == SignalState::Running);
    latest_by_task(signals)
        .into_iter()
        .filter(|signal| {
            signal.state == SignalState::Running
                || (!running && signal.state == SignalState::Pending)
        })
        .map(|signal| {
            // La señal inicial (pendiente) lleva el objetivo; las de inicio no.
            let goal = signals
                .iter()
                .find(|s| s.task == signal.task && s.state == SignalState::Pending)
                .map(|s| s.message.clone())
                .unwrap_or_else(|| signal.message.clone());
            format!(
                "{} · {} · {} · {}",
                signal.task,
                signal.to,
                signal.state.as_str(),
                goal
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(task: &str, to: &str, state: SignalState, message: &str) -> Signal {
        Signal {
            seq: 0,
            task: task.into(),
            from: "coordinador".into(),
            to: to.into(),
            state,
            message: message.into(),
        }
    }

    #[test]
    fn lista_agentes_con_su_estado() {
        let list = vec![
            sig("t1", "implementer", SignalState::Pending, "parchear login"),
            sig("t1", "implementer", SignalState::Running, "empieza la tarea"),
            sig("t2", "reviewer", SignalState::Done, "ok"),
        ];
        let items = agent_items(&["orchestrator".to_string()], &list);
        assert_eq!(items[0], "implementer · en_curso (t1)");
        assert_eq!(items[1], "orchestrator · inactivo");
        assert_eq!(items[2], "reviewer · terminada (t2)");
    }

    #[test]
    fn el_activo_muestra_la_tarea_en_curso_y_su_objetivo() {
        let list = vec![
            sig("t1", "implementer", SignalState::Pending, "parchear login"),
            sig("t1", "implementer", SignalState::Running, "empieza la tarea"),
            sig("t2", "reviewer", SignalState::Pending, "revisar diff"),
        ];
        let active = active_items(&list);
        assert_eq!(active.len(), 1, "{active:?}");
        assert!(active[0].contains("t1 · implementer · en_curso"), "{active:?}");
        assert!(active[0].contains("parchear login"), "{active:?}");
        assert!(active_items(&[]).is_empty());
    }
}
