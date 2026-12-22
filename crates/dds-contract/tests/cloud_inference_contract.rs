use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult, CloudProviderStatus,
};
use dds_contract::{cloud_finish_reason, cloud_inference_topics, topics};

#[test]
fn cloud_inference_overlay_preserves_19_canonical_topics() {
    assert_eq!(topics::ALL.len(), 19);
    assert_eq!(cloud_inference_topics::ALL.len(), 4);
    for topic in cloud_inference_topics::ALL {
        assert!(
            !topics::ALL.contains(&topic),
            "overlay topic {topic} must not collide with canonical topics::ALL"
        );
    }
}

#[test]
fn cloud_inference_idl_declares_expected_structs_and_keys() {
    let idl = include_str!("../idl/CloudInferenceV2.idl");
    assert!(idl.contains("module dds_llm_cloud_v2"));
    for ty in [
        "struct CloudInferenceRequest",
        "struct CloudInferenceResult",
        "struct CloudInferenceError",
        "struct CloudProviderStatus",
    ] {
        assert!(idl.contains(ty), "missing {ty} in CloudInferenceV2.idl");
    }
    // Only CloudProviderStatus has @key (gateway_id); request/result/error are keyless.
    assert_eq!(idl.matches("@key").count(), 1);
    assert!(idl.contains("@key string gateway_id;"));
}

#[test]
fn cloud_inference_types_support_tools_and_unknown_cost_semantics() {
    let req = CloudInferenceRequest {
        request_id: "req-1#t0".into(),
        task_id: "task-1".into(),
        workflow_id: "wf-1".into(),
        agent_id: "agent-1".into(),
        model_name: "z-ai/glm-5.3".into(),
        messages_json: r#"[{"role":"user","content":"hi"}]"#.into(),
        tools_json: r#"[{"type":"function","function":{"name":"filesystem_read_file","description":"read","parameters":{}}}]"#.into(),
        tool_choice: "auto".into(),
        temperature: 0.0,
        max_tokens: 4096,
        stream: false,
        lenient_truncation: true,
        security_level: 0,
        provider_constraint: "CLOUD_ONLY".into(),
        created_at_ns: 42,
    };
    assert_eq!(req.provider_constraint, "CLOUD_ONLY");

    let res = CloudInferenceResult {
        request_id: req.request_id.clone(),
        seq_num: 0,
        content: String::new(),
        tool_calls_json: r#"[{"id":"c1","type":"function","function":{"name":"filesystem_read_file","arguments":"{}"}}]"#.into(),
        is_final: true,
        finish_reason: cloud_finish_reason::TOOL_CALLS,
        model_used: "z-ai/glm-5.3".into(),
        provider_used: "openrouter".into(),
        generation_id: "gen-123".into(),
        tokens_prompt: 100,
        tokens_completion: 20,
        cost_microusd: 0,
        cost_known: false,
        emitted_at_ns: 99,
    };
    assert!(!res.cost_known);
    assert_eq!(res.finish_reason, cloud_finish_reason::TOOL_CALLS);

    let err = CloudInferenceError {
        request_id: req.request_id,
        error_code: 403,
        error_kind: "policy_denied".into(),
        error_message: "agent not authorized".into(),
        provider: "llm-gateway".into(),
        retriable: false,
        emitted_at_ns: 100,
    };
    assert_eq!(err.error_code, 403);

    let status = CloudProviderStatus {
        gateway_id: "gw-1".into(),
        provider: "openrouter".into(),
        slots_idle: 8,
        slots_processing: 0,
        circuit_state: "closed".into(),
        ready: true,
        updated_at_ns: 101,
    };
    assert!(status.ready);
}
