//! Reparto de trabajo: crear un subagente, ejecutarlo y devolver su respuesta.

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, bail};

use crate::agent::{Agent, AgentOptions};
use crate::models::Role;
use crate::tools::ToolRegistry;

use super::limits::SLOT_WAIT;
use super::{Mandate, Orchestra};

impl Orchestra {
    /// Reparte trabajo: crea un subagente, lo ejecuta y devuelve su respuesta.
    pub fn spawn(
        self: &Arc<Self>,
        depth: usize,
        role_name: &str,
        goal: &str,
        context: &str,
        mandate: Mandate,
    ) -> Result<String> {
        if goal.trim().is_empty() {
            bail!("el objetivo del subagente está vacío");
        }
        if depth > self.limits.max_depth {
            bail!(
                "profundidad máxima {} alcanzada; resuelve esta parte tú mismo",
                self.limits.max_depth
            );
        }
        if mandate.agents == 0 {
            bail!(
                "el mandato de este subárbol no permite más subagentes; resuelve esta parte tú mismo"
            );
        }

        let role = Role::parse(role_name).unwrap_or(Role::Worker);
        let model = self.model_for(role);
        if model.is_empty() {
            bail!(
                "no hay modelos instalados en el backend {}",
                self.backend().label()
            );
        }
        let slots = self.slots_for(&model);

        let _slot = self.reserve(slots, SLOT_WAIT)?;
        let started = Instant::now();
        let result = self.run_agent(depth, role, &model, goal, context, mandate);
        match &result {
            Ok(_) => eprintln!(
                "  ✓ nivel {depth} ({role_name}) · {:.1}s",
                started.elapsed().as_secs_f64()
            ),
            Err(err) => eprintln!("  ✗ nivel {depth} ({role_name}): {err:#}"),
        }
        result
    }

    fn run_agent(
        self: &Arc<Self>,
        depth: usize,
        role: Role,
        model: &str,
        goal: &str,
        context: &str,
        mandate: Mandate,
    ) -> Result<String> {
        eprintln!(
            "  ↳ nivel {depth} · rol {} · modelo {model} · {} agente(s) libres",
            role.as_str(),
            self.agents_left()
        );

        let tools = Arc::new(ToolRegistry::for_role(self, depth, role, mandate));
        let mut agent = Agent::new(
            self.backend().provider(model),
            tools,
            self.system_prompt(depth, role, mandate),
            AgentOptions {
                memory: Some(self.memory.clone()),
                embedder: self.embedder.clone(),
                reflect: self.limits.reflect,
                reflect_tools: Some(Arc::new(ToolRegistry::memory_only(self))),
                goal: Some(self.goal.clone()),
                rules: crate::rules::load(self.workspace.root()).map(|rules| rules.block),
                depth,
                max_steps: mandate.steps.min(self.limits.steps).max(1),
            },
        );

        let input = if context.trim().is_empty() {
            goal.to_string()
        } else {
            format!(
                "Contexto del padre:\n{}\n\nObjetivo:\n{goal}",
                context.trim()
            )
        };
        agent.run(&input)
    }
}
