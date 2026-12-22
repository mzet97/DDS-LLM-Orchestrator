//! Loopback DDS real (feature `dds`): publica `Workflow.Intent` num domínio
//! isolado, o router (provider mock) publica `Routing.Decision`, e o
//! validador real do workflow-engine aceita em shadow. Executar com:
//! `CYCLONEDDS_STATIC=1 cargo test -p decision-router --features dds --test dds_loopback -- --test-threads=1`
#![cfg(feature = "dds")]

use dds_contract::workflow::dds_llm_workflow_v1::WorkflowIntent;
use dds_dataspace::workflow_space::{
    dds_impl::DdsWorkflowSpace, WorkflowSpaceApi, WorkflowSpaceLimits,
};
use decision_router::audit::AuditSink;
use decision_router::contract::Q12Decision;
use decision_router::provider::MockProvider;
use decision_router::{DecisionRouter, RouterConfig};
use futures::StreamExt;
use std::sync::Arc;
use std::time::Duration;

fn ws(s: String) -> cyclonedds::DdsString {
    s.try_into().unwrap()
}

#[tokio::test]
async fn loopback_intent_to_shadow_decision() {
    let domain = 229u32;
    let space = Arc::new(DdsWorkflowSpace::new(domain, WorkflowSpaceLimits::default()).unwrap());
    let mut decisions = space.subscribe_decisions();

    let q12 = Q12Decision {
        qos_profile: "QI_BALANCED".into(),
        needs_planning: false,
        complexity: 1,
        urgency: 0,
        cap__rust_refactor: false,
        cap__python_refactor: false,
        cap__unit_testing: false,
        cap__security_audit: false,
        cap__code_review: false,
        cap__research: false,
        cap__summarization: false,
        cap__translation: false,
    };
    let router = DecisionRouter::new(
        RouterConfig::default(),
        MockProvider::new(q12),
        AuditSink::disabled(),
    );
    let serve_space = Arc::clone(&space);
    let serve = tokio::spawn(async move {
        // Replica o loop de dds::serve com o mesmo space (um participant por
        // processo de teste seria o caminho de produção; aqui o transporte
        // DDS real é exercido via segundo participant abaixo).
        let _ = serve_space;
        router
    });

    // Segundo participant: é o que o binário faria em produção.
    let router = serve.await.unwrap();
    let router_space =
        Arc::new(DdsWorkflowSpace::new(domain, WorkflowSpaceLimits::default()).unwrap());
    let mut intents = router_space.subscribe_intents();
    let publisher_space = Arc::clone(&space);
    let intent = WorkflowIntent {
        request_id: ws("req-loop-1".into()),
        workflow_id: ws("wf-loop-1".into()),
        client_id: ws("test".into()),
        schema_version: 1,
        intent_revision: 1,
        command: 0,
        expected_plan_revision: 0,
        prompt: ws("resuma este relatório".into()),
        created_at_ns: 1_000,
        deadline_ns: u64::MAX / 2,
        security_context_ref: ws("ctx".into()),
        policy_revision: 7,
        questions_revision: 2,
        capability_catalog_revision: 1,
        checkpoint_revision: ws(String::new()),
        max_tokens: 100,
        max_cost_microunits: 0,
        budget_unit: ws("MICRO_USD".into()),
        fallback_template_id: ws(String::new()),
        payload_hash: ws(String::new()),
    };
    publisher_space.write_intent(intent.clone()).await.unwrap();

    let got_intent = tokio::time::timeout(Duration::from_secs(20), intents.next())
        .await
        .expect("timeout esperando intent no loopback DDS")
        .expect("stream de intents fechou");
    let outcome = router.process_intent(&got_intent).await.unwrap();
    let decision = match outcome {
        decision_router::Outcome::Decided(d) => *d,
        other => panic!("esperava Decided, veio {other:?}"),
    };
    router_space.write_decision(decision).await.unwrap();

    let got = tokio::time::timeout(Duration::from_secs(20), decisions.next())
        .await
        .expect("timeout esperando decision no loopback DDS")
        .expect("stream de decisions fechou");
    assert_eq!(got.request_id.to_string(), "req-loop-1");
    let verdict = workflow_engine::decision::validate(
        &got,
        &intent,
        &workflow_engine::decision::DecisionPolicy::default(),
        None,
    );
    assert!(
        matches!(
            verdict,
            workflow_engine::decision::Verdict::Accept {
                shadow_only: true,
                ..
            }
        ),
        "veredito inesperado: {verdict:?}"
    );
}
