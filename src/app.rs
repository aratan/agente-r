//! Construcción del agente raíz: herramientas, reglas y opciones.

use std::sync::Arc;

use crate::agent::{Agent, AgentOptions};
use crate::models::Role;
use crate::orchestra::Orchestra;
use crate::rules;
use crate::tools::ToolRegistry;

pub(crate) fn build_agent(orchestra: &Arc<Orchestra>, model: &str) -> Agent {
    let mandate = orchestra.root_mandate();
    let tools = Arc::new(ToolRegistry::for_role(
        orchestra,
        0,
        Role::Worker,
        mandate,
        None,
    ));
    Agent::new(
        orchestra.backend().provider(model),
        tools,
        orchestra.system_prompt(0, Role::Worker, mandate, None),
        AgentOptions {
            memory: Some(orchestra.memory.clone()),
            embedder: orchestra.embedder.clone(),
            reflect: orchestra.limits.reflect,
            reflect_tools: Some(Arc::new(ToolRegistry::memory_only(orchestra))),
            goal: Some(orchestra.goal.clone()),
            rules: rules::load(orchestra.workspace.root()).map(|rules| rules.block),
            signals: Some(orchestra.signals.clone()),
            depth: 0,
            max_steps: orchestra.limits.steps,
        },
    )
}
