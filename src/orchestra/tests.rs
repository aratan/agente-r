use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::slots::SlotGuard;
use super::*;
use crate::workspace_for_tests;

fn specs_flojo() -> Specs {
    Specs {
        cores: 4,
        ram_gb: 8.0,
        vram_gb: None,
        gpu: None,
    }
}

fn limites(max_agents: usize) -> Limits {
    Limits {
        max_depth: 1,
        max_agents,
        steps: 3,
        reflect: false,
        context_tokens: 64 * 1024,
    }
}

fn orchestra(tag: &str, limits: Limits) -> Arc<Orchestra> {
    let ws = workspace_for_tests(tag);
    let memory = Arc::new(Mutex::new(
        Memory::open(ws.root().join(".agent/memory.json"), 50).unwrap(),
    ));
    Arc::new(Orchestra::new(
        Backend::ollama("http://127.0.0.1:1"),
        specs_flojo(),
        vec![Model {
            id: "test:7b".into(),
            params_b: 7.0,
            size_gb: 4.0,
            family: "test".into(),
            loaded: None,
            vision: false,
        }],
        ws,
        memory,
        Arc::new(Mutex::new(None)),
        Arc::new(Mutex::new(WebState::new())),
        None,
        Arc::new(GoalState::new()),
        limits,
    ))
}

#[test]
fn el_proveedor_se_cambia_en_caliente_para_los_subagentes() {
    let orch = orchestra("orch-provider", limites(2));
    assert_eq!(orch.backend().slug(), "ollama");
    orch.set_provider(
        Backend::llamacpp("http://10.0.0.5:8083/v1").with_token_key(""),
        vec![Model {
            id: "remoto".into(),
            params_b: 0.0,
            size_gb: 0.0,
            family: "llamacpp".into(),
            loaded: None,
            vision: false,
        }],
    );
    assert_eq!(orch.backend().url, "http://10.0.0.5:8083");
    assert_eq!(orch.backend().token_key, "");
    assert_eq!(orch.models()[0].id, "remoto");
    assert_eq!(orch.model_for(Role::Worker), "remoto");
}

#[test]
fn profundidad_y_presupuesto_se_respetan() {
    let orch = orchestra("orch", limites(0));
    // El mandato permite trabajar: lo que se agota es el tope global.
    let mandate = Mandate {
        agents: 5,
        steps: 3,
    };
    // Sin presupuesto no se admite ningún subagente.
    let err = orch
        .spawn(1, "worker", "hola", "", mandate)
        .unwrap_err()
        .to_string();
    assert!(err.contains("presupuesto"), "{err}");
    // Profundidad excesiva se rechaza antes de intentar nada.
    let err = orch
        .spawn(9, "worker", "hola", "", mandate)
        .unwrap_err()
        .to_string();
    assert!(err.contains("profundidad"), "{err}");
    assert_eq!(orch.parallel, 1);
}

#[test]
fn el_mandato_vacio_rechaza_sin_gastar_presupuesto() {
    let orch = orchestra("orch-mandato", limites(4));
    let vacio = Mandate {
        agents: 0,
        steps: 3,
    };
    let err = orch
        .spawn(1, "worker", "hola", "", vacio)
        .unwrap_err()
        .to_string();
    assert!(err.contains("mandato"), "{err}");
    assert_eq!(orch.agents_left(), 4, "un rechazo no debe gastar agentes");
}

#[test]
fn el_mandato_se_reparte_del_padre_al_hijo() {
    let raiz = Mandate {
        agents: 12,
        steps: 8,
    };
    let hijo = raiz.split();
    assert_eq!(hijo.agents, 6);
    assert_eq!(hijo.steps, 4);
    // Suelo: un hijo siempre puede pensar, actuar y responder.
    let minimo = Mandate {
        agents: 1,
        steps: 1,
    };
    assert_eq!(minimo.split().agents, 1);
    assert_eq!(minimo.split().steps, 3);
    // Tres hermanos: cada uno la mitad de su parte justa.
    assert_eq!(raiz.share(3).agents, 2);
}

#[test]
fn no_se_pierde_presupuesto_si_no_hay_hueco() {
    let orch = orchestra("orch-hueco", limites(4));
    let antes = orch.agents_left();
    // Ocupamos el único hueco a mano y pedimos otro con una espera corta.
    orch.acquire_slot(1, Duration::from_millis(10)).unwrap();
    let err = match orch.reserve(1, Duration::from_millis(50)) {
        Ok(_) => panic!("no debía haber hueco libre"),
        Err(err) => err.to_string(),
    };
    assert!(err.contains("hueco"), "{err}");
    assert_eq!(
        orch.agents_left(),
        antes,
        "el presupuesto se perdió al agotar la espera de hueco"
    );
    assert_eq!(orch.running(), 1, "el hueco sigue siendo nuestro");
}

#[test]
fn el_hueco_se_libera_aunque_haya_panico() {
    let orch = orchestra("orch-panico", limites(4));
    let clon = orch.clone();
    let resultado = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        clon.acquire_slot(1, Duration::from_millis(10)).unwrap();
        let _slot = SlotGuard { orch: &clon };
        panic!("fallo simulado del subagente");
    }));
    assert!(resultado.is_err(), "el pánico debía propagarse");
    assert_eq!(orch.running(), 0, "el hueco quedó ocupado tras el pánico");
}
