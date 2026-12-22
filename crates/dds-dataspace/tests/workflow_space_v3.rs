//! Testes do overlay de tier/modelo (W4): Workflow.TierDirective e
//! Workflow.NodeTiers.
//!
//! Roda nos dois modos: sem a feature dds (mock) e com dds (round trip real
//! entre dois participants, dominio isolado 95).
#![allow(clippy::unwrap_used)]

use dds_contract::workflow_v3::dds_llm_workflow_v3::{NodeTier, TierDirective, WorkflowNodeTiers};
use dds_dataspace::workflow_space_v3::{
    InMemoryWorkflowSpaceV3, WorkflowSpaceV3Api, WorkflowSpaceV3Error, WorkflowSpaceV3Limits,
};

#[cfg(feature = "dds")]
fn s(v: &str) -> cyclonedds::DdsString {
    v.try_into().expect("DdsString")
}
#[cfg(not(feature = "dds"))]
fn s(v: &str) -> String {
    v.to_string()
}

#[cfg(feature = "dds")]
fn seq<T, const N: usize>(v: Vec<T>) -> cyclonedds::DdsBoundedSequence<T, N> {
    cyclonedds::DdsBoundedSequence::from_vec(v).expect("sequencia")
}
#[cfg(not(feature = "dds"))]
fn seq<T, const N: usize>(v: Vec<T>) -> Vec<T> {
    v
}

fn directive(tier: i32, created_at_ns: u64) -> TierDirective {
    TierDirective {
        request_id: s("req-v3"),
        tier,
        created_at_ns,
        payload_hash: s("h"),
    }
}

fn node_tiers(plan_hash: &str, created_at_ns: u64) -> WorkflowNodeTiers {
    WorkflowNodeTiers {
        workflow_id: s("wf-v3"),
        plan_revision: 1,
        schema_version: 1,
        plan_hash: s(plan_hash),
        nodes: seq::<_, 32>(vec![NodeTier {
            node_id: s("audit"),
            difficulty_tier_requested: 2,
            difficulty_tier_effective: 0,
            openrouter_model_requested: s("z-ai/glm-5.3"),
            openrouter_model_resolved: s("deepseek/deepseek-v4.1-flash-1017"),
        }]),
        created_at_ns,
    }
}

#[tokio::test]
#[allow(clippy::iter_next_slice)] // com `dds` os campos são DdsBoundedSequence
async fn in_memory_admits_replay_and_rejects_conflict() {
    let space = InMemoryWorkflowSpaceV3::new(WorkflowSpaceV3Limits::default());

    space.write_tier_directive(directive(1, 10)).await.unwrap();
    // replay identico e idempotente
    space.write_tier_directive(directive(1, 10)).await.unwrap();
    let got = space
        .read_tier_directive("req-v3")
        .await
        .unwrap()
        .expect("lida");
    assert_eq!(got.tier, 1);

    // mesma chave com identidade diferente = conflito
    let err = space
        .write_tier_directive(directive(3, 99))
        .await
        .unwrap_err();
    assert!(matches!(err, WorkflowSpaceV3Error::Conflict { .. }));

    space
        .write_node_tiers(node_tiers("hash-1", 20))
        .await
        .unwrap();
    let got = space
        .read_node_tiers("wf-v3", 1)
        .await
        .unwrap()
        .expect("lida");
    assert_eq!(got.plan_hash.to_string(), "hash-1");
    assert_eq!(got.nodes.len(), 1);
    assert_eq!(
        got.nodes.iter().next().unwrap().difficulty_tier_effective,
        0
    );

    let counts = space.instance_counts();
    assert_eq!(counts["Workflow.TierDirective"], 1);
    assert_eq!(counts["Workflow.NodeTiers"], 1);
}

#[tokio::test]
async fn in_memory_rejects_invalid_schema_version() {
    let space = InMemoryWorkflowSpaceV3::new(WorkflowSpaceV3Limits::default());
    let mut bad = node_tiers("hash-1", 20);
    bad.schema_version = 2;
    let err = space.write_node_tiers(bad).await.unwrap_err();
    assert!(matches!(
        err,
        WorkflowSpaceV3Error::InvalidSchemaVersion {
            expected: 1,
            got: 2,
            ..
        }
    ));
}

#[tokio::test]
async fn in_memory_respects_capacity() {
    let space = InMemoryWorkflowSpaceV3::new(WorkflowSpaceV3Limits {
        max_instances_tier_directive: 1,
        max_instances_node_tiers: 1,
    });
    space.write_tier_directive(directive(1, 1)).await.unwrap();
    let mut other = directive(1, 2);
    other.request_id = s("req-outro");
    let err = space.write_tier_directive(other).await.unwrap_err();
    assert!(matches!(err, WorkflowSpaceV3Error::CapacityFull { .. }));
}

#[cfg(feature = "dds")]
#[tokio::test]
#[allow(clippy::iter_next_slice)] // com `dds` os campos são DdsBoundedSequence
async fn dds_v3_space_round_trip_between_two_participants() {
    use dds_dataspace::workflow_space_v3::dds_impl::DdsWorkflowSpaceV3;
    use std::time::Duration;

    const DOMAIN: u32 = 95;
    let a = DdsWorkflowSpaceV3::new(DOMAIN, WorkflowSpaceV3Limits::default()).expect("A");
    let b = DdsWorkflowSpaceV3::new(DOMAIN, WorkflowSpaceV3Limits::default()).expect("B");

    a.write_tier_directive(directive(2, 10)).await.unwrap();
    a.write_node_tiers(node_tiers("hash-1", 20)).await.unwrap();

    let mut got_dir = None;
    let mut got_tiers = None;
    for _ in 0..200 {
        if got_dir.is_none() {
            got_dir = b.read_tier_directive("req-v3").await.unwrap();
        }
        if got_tiers.is_none() {
            got_tiers = b.read_node_tiers("wf-v3", 1).await.unwrap();
        }
        if got_dir.is_some() && got_tiers.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let got_dir = got_dir.expect("TierDirective entregue no mesh");
    assert_eq!(got_dir.tier, 2);
    let got_tiers = got_tiers.expect("Workflow.NodeTiers entregue no mesh");
    assert_eq!(got_tiers.plan_hash.to_string(), "hash-1");
    let node = got_tiers.nodes.iter().next().expect("no");
    assert_eq!(node.node_id.to_string(), "audit");
    assert_eq!(node.difficulty_tier_requested, 2);
    assert_eq!(node.difficulty_tier_effective, 0);
    assert_eq!(
        node.openrouter_model_resolved.to_string(),
        "deepseek/deepseek-v4.1-flash-1017"
    );

    drop(a);
    drop(b);
}
