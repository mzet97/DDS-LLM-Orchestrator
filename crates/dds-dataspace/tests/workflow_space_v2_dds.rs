//! Cobertura do `WorkflowSpaceV2` em modo DDS (a pendência registrada em
//! `CLOUD_MIGRATION_GATES.json`): os testes do módulo interno só compilam
//! com os tipos do mock. Aqui o round trip é entre DOIS participants no mesmo
//! domínio — escrita em A, leitura do mesh em B.
//!
//! Domínio isolado (≤232) e sem threads paralelas:
//! `CYCLONEDDS_STATIC=1 cargo test -p dds-dataspace --features dds --test workflow_space_v2_dds -- --test-threads=1`
#![cfg(feature = "dds")]

use dds_contract::workflow_v2::dds_llm_workflow_v2 as w2;
use dds_dataspace::workflow_space_v2::dds_impl::DdsWorkflowSpaceV2;
use dds_dataspace::workflow_space_v2::{WorkflowSpaceV2Api, WorkflowSpaceV2Limits};
use std::time::Duration;

const DOMAIN: u32 = 94;

fn s(v: &str) -> cyclonedds::DdsString {
    v.try_into().expect("DdsString")
}

fn seq<T, const N: usize>(v: Vec<T>) -> cyclonedds::DdsBoundedSequence<T, N> {
    cyclonedds::DdsBoundedSequence::from_vec(v).expect("sequência dentro do limite")
}

fn request() -> w2::WorkflowRequest {
    w2::WorkflowRequest {
        request_id: s("req-v3-1"),
        workflow_id: s("wf-v3-1"),
        client_id: s("cliente"),
        schema_version: 1,
        intent: s("auditar"),
        qos_profile: 1,
        mode: 0,
        max_parallelism: 2,
        deadline_ms: 60_000,
        budget_microusd: 500_000,
        output_format: 0,
        approval: 1,
        privacy: 0,
        requested_steps: seq::<_, 32>(vec![w2::RequestedStep {
            node_id: s("audit"),
            goal: s("auditar"),
            depends_on: seq::<_, 32>(vec![]),
            qos_override: -1,
            output_type: 1,
        }]),
        attachments: seq::<_, 16>(vec![]),
        policy_revision: 1,
        capability_catalog_revision: 2,
        created_at_ns: 1,
        payload_hash: s("h"),
    }
}

fn plan_meta() -> w2::WorkflowPlanMeta {
    w2::WorkflowPlanMeta {
        workflow_id: s("wf-v3-1"),
        plan_revision: 1,
        schema_version: 1,
        request_id: s("req-v3-1"),
        intent_revision: 1,
        effective_decision_id: s("dec-1"),
        final_node_id: s("audit"),
        plan_hash: s("hash-1"),
        prompt_hash: s("ph"),
        policy_hash: s("pol"),
        catalog_hash: s("cat"),
        planner_model: s("openai/gpt-6-luna"),
        approval_state: 0,
        workflow_qos_profile: 1,
        max_parallelism: 2,
        nodes: seq::<_, 32>(vec![w2::PlanNodeMeta {
            node_id: s("audit"),
            action: 0,
            effective_qos_profile: 1,
            endpoint_profile_id: s("dds-profile-critical-v1"),
            approval_required: false,
            input_refs: seq::<_, 16>(vec![w2::PlanInputRef {
                name: s("pedido"),
                source: 0,
                node_id: s(""),
                output_key: s("intent"),
            }]),
            outputs: seq::<_, 8>(vec![w2::PlanOutputDecl {
                key: s("findings"),
                output_type: 1,
            }]),
        }]),
        created_at_ns: 2,
    }
}

fn approval() -> w2::WorkflowApproval {
    w2::WorkflowApproval {
        workflow_id: s("wf-v3-1"),
        plan_revision: 1,
        schema_version: 1,
        approved_by: s("operador"),
        decision: 0,
        reason: s("ok"),
        created_at_ns: 3,
    }
}

fn result() -> w2::WorkflowResult {
    w2::WorkflowResult {
        workflow_id: s("wf-v3-1"),
        plan_revision: 1,
        schema_version: 1,
        request_id: s("req-v3-1"),
        plan_hash: s("hash-1"),
        status: 0,
        output_format: 0,
        final_artifact_ref: s("artifact://final"),
        node_results: seq::<_, 32>(vec![w2::NodeResult {
            node_id: s("audit"),
            task_id: s("laya1-x"),
            status: 0,
            result_ref: s("artifact://audit"),
            error_code: s(""),
        }]),
        metrics: w2::WorkflowMetrics {
            planning_latency_ms: 10,
            execution_latency_ms: 20,
            api_input_tokens: 11,
            api_output_tokens: 7,
            api_cost_microusd: 500,
        },
        errors: seq::<_, 32>(vec![]),
        created_at_ns: 4,
    }
}

/// Round trip real: A escreve, B lê do mesh (com retry — a entrega é
/// assíncrona).
#[tokio::test]
async fn dds_v2_space_round_trip_between_two_participants() {
    let a = DdsWorkflowSpaceV2::new(DOMAIN, WorkflowSpaceV2Limits::default()).expect("A");
    let b = DdsWorkflowSpaceV2::new(DOMAIN, WorkflowSpaceV2Limits::default()).expect("B");

    a.write_request(request()).await.expect("write request");
    a.write_plan_meta(plan_meta())
        .await
        .expect("write plan_meta");
    a.write_approval(approval()).await.expect("write approval");
    a.write_result(result()).await.expect("write result");

    let mut got_req = None;
    let mut got_meta = None;
    let mut got_app = None;
    let mut got_res = None;
    for _ in 0..200 {
        if got_req.is_none() {
            got_req = b.read_request("req-v3-1").await.expect("read request");
        }
        if got_meta.is_none() {
            got_meta = b
                .read_plan_meta("wf-v3-1", 1)
                .await
                .expect("read plan_meta");
        }
        if got_app.is_none() {
            got_app = b.read_approval("wf-v3-1", 1).await.expect("read approval");
        }
        if got_res.is_none() {
            got_res = b.read_result("wf-v3-1", 1).await.expect("read result");
        }
        if got_req.is_some() && got_meta.is_some() && got_app.is_some() && got_res.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let got_req = got_req.expect("Workflow.Request entregue no mesh");
    assert_eq!(got_req.request_id.to_string(), "req-v3-1");
    assert_eq!(got_req.workflow_id.to_string(), "wf-v3-1");
    assert_eq!(got_req.capability_catalog_revision, 2);
    assert_eq!(got_req.requested_steps.len(), 1);

    let got_meta = got_meta.expect("Workflow.PlanMeta entregue no mesh");
    assert_eq!(got_meta.plan_hash.to_string(), "hash-1");
    assert_eq!(got_meta.planner_model.to_string(), "openai/gpt-6-luna");
    assert_eq!(got_meta.nodes.len(), 1);
    let node = got_meta.nodes.iter().next().expect("nó");
    assert_eq!(node.node_id.to_string(), "audit");
    assert_eq!(node.input_refs.len(), 1);
    assert_eq!(node.outputs.len(), 1);

    let got_app = got_app.expect("Workflow.Approval entregue no mesh");
    assert_eq!(got_app.approved_by.to_string(), "operador");
    assert_eq!(got_app.decision, 0);

    let got_res = got_res.expect("Workflow.Result entregue no mesh");
    assert_eq!(got_res.final_artifact_ref.to_string(), "artifact://final");
    assert_eq!(got_res.metrics.api_cost_microusd, 500);
    assert_eq!(got_res.node_results.len(), 1);

    // sem `shutdown` na impl DDS: o drop dos participants encerra a malha
    drop(a);
    drop(b);
}
