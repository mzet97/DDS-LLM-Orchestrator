use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dds_contract::cloud_finish_reason;
use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult,
};
use dds_contract::generated::dds_llm_orchestrator::SecurityPolicySnapshot;
use llm_gateway::cloud_service::{CloudGatewayConfig, CloudGatewayService};
use llm_gateway::failover::CircuitBreakerConfig;
use llm_gateway::providers::{ChunkSink, CloudInferenceProvider};
use policy_engine::DistributedPolicy;

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

fn valid_policy_snapshot() -> SecurityPolicySnapshot {
    let policy_json = serde_json::json!({
        "version": 1,
        "rules": {
            "llm_inference": {
                "allowed_agents": ["camp"],
                "agent_policies": {
                    "camp": {
                        "allowed_security_levels": ["PUBLIC"],
                        "allowed_providers": ["openrouter"],
                        "max_tokens_per_request": 4096,
                        "max_temperature": 0.3
                    }
                },
                "default_action": "DENY"
            },
            "security_routing": {
                "PUBLIC": { "allowed_providers": ["openrouter"] }
            }
        }
    })
    .to_string();

    SecurityPolicySnapshot {
        policy_id: "default".into(),
        version: 1,
        policy_json,
        published_by: "policy-engine-test".into(),
        timestamp_ns: now_ns(),
    }
}

fn base_req() -> CloudInferenceRequest {
    CloudInferenceRequest {
        request_id: "req-1#t0".into(),
        task_id: "task-1".into(),
        workflow_id: "wf-1".into(),
        agent_id: "camp-a1".into(),
        model_name: "z-ai/glm-5.3".into(),
        messages_json: r#"[{"role":"user","content":"ola"}]"#.into(),
        tools_json: String::new(),
        tool_choice: String::new(),
        temperature: 0.0,
        max_tokens: 1024,
        stream: false,
        lenient_truncation: true,
        security_level: 0,
        provider_constraint: "CLOUD_ONLY".into(),
        created_at_ns: now_ns(),
    }
}

struct MockCloudProvider {
    calls: AtomicU32,
    fail_code: AtomicU32,
    return_tool_calls: bool,
}

impl MockCloudProvider {
    fn ok() -> Self {
        Self {
            calls: AtomicU32::new(0),
            fail_code: AtomicU32::new(0),
            return_tool_calls: false,
        }
    }

    fn with_tools() -> Self {
        Self {
            calls: AtomicU32::new(0),
            fail_code: AtomicU32::new(0),
            return_tool_calls: true,
        }
    }

    fn failing(code: u32) -> Self {
        Self {
            calls: AtomicU32::new(0),
            fail_code: AtomicU32::new(code),
            return_tool_calls: false,
        }
    }
}

#[async_trait::async_trait]
impl CloudInferenceProvider for MockCloudProvider {
    fn provider_name(&self) -> &str {
        "openrouter"
    }

    async fn execute_cloud(
        &self,
        request: &CloudInferenceRequest,
        sink: ChunkSink<'_>,
    ) -> Result<(), CloudInferenceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let fail = self.fail_code.load(Ordering::SeqCst);
        if fail != 0 {
            return Err(CloudInferenceError {
                request_id: request.request_id.clone(),
                error_code: fail as i32,
                error_kind: "mock_error".into(),
                error_message: "simulated failure".into(),
                provider: "openrouter".into(),
                retriable: fail >= 500 || fail == 429,
                emitted_at_ns: now_ns(),
            });
        }
        let tool_calls_json = if self.return_tool_calls {
            r#"[{"id":"call_1","type":"function","function":{"name":"filesystem_read_file","arguments":"{\"path\":\"a.txt\"}"}}]"#.to_string()
        } else {
            String::new()
        };
        sink(CloudInferenceResult {
            request_id: request.request_id.clone(),
            seq_num: 0,
            content: if self.return_tool_calls {
                String::new()
            } else {
                "resposta ok".into()
            },
            tool_calls_json,
            is_final: true,
            finish_reason: if self.return_tool_calls {
                cloud_finish_reason::TOOL_CALLS
            } else {
                cloud_finish_reason::STOP
            },
            model_used: request.model_name.clone(),
            provider_used: "openrouter".into(),
            generation_id: "gen-mock-1".into(),
            tokens_prompt: 12,
            tokens_completion: 5,
            cost_microusd: 0,
            cost_known: false,
            emitted_at_ns: now_ns(),
        })
        .map_err(|e| CloudInferenceError {
            request_id: request.request_id.clone(),
            error_code: 500,
            error_kind: "sink".into(),
            error_message: e,
            provider: "llm-gateway".into(),
            retriable: false,
            emitted_at_ns: now_ns(),
        })
    }
}

#[tokio::test]
async fn gateway_is_fail_closed_without_policy_snapshot() {
    let provider = Arc::new(MockCloudProvider::ok());
    let policy = Arc::new(DistributedPolicy::default());
    let svc = CloudGatewayService::new(CloudGatewayConfig::default(), provider.clone(), policy);

    assert!(
        !svc.status().ready,
        "sem policy snapshot, ready deve ser false"
    );

    let mut chunks = Vec::new();
    let err = svc
        .handle_request(&base_req(), &mut |c| {
            chunks.push(c);
            Ok(())
        })
        .await
        .expect_err("deve negar sem snapshot");

    assert_eq!(err.error_code, 403);
    assert_eq!(err.error_kind, "no_snapshot");
    assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn gateway_rejects_local_only_and_enforces_token_and_temp_limits() {
    let provider = Arc::new(MockCloudProvider::ok());
    let policy = Arc::new(DistributedPolicy::default());
    policy
        .ingest_snapshot(&valid_policy_snapshot())
        .expect("snapshot valido");
    let svc = CloudGatewayService::new(CloudGatewayConfig::default(), provider.clone(), policy);
    assert!(svc.status().ready);

    // LOCAL_ONLY deve ser rejeitado
    let mut local_req = base_req();
    local_req.provider_constraint = "LOCAL_ONLY".into();
    let err = svc
        .handle_request(&local_req, &mut |_| Ok(()))
        .await
        .expect_err("LOCAL_ONLY recusado");
    assert_eq!(err.error_code, 400);
    assert_eq!(err.error_kind, "local_only_rejected");

    // max_tokens > 4096 negado pela politica
    let mut big_req = base_req();
    big_req.max_tokens = 8192;
    let err = svc
        .handle_request(&big_req, &mut |_| Ok(()))
        .await
        .expect_err("max_tokens excedido");
    assert_eq!(err.error_code, 403);
    assert_eq!(err.error_kind, "limit_denied");

    // temperature > 0.3 negado pela politica
    let mut hot_req = base_req();
    hot_req.temperature = 0.9;
    let err = svc
        .handle_request(&hot_req, &mut |_| Ok(()))
        .await
        .expect_err("temperature excedida");
    assert_eq!(err.error_code, 403);
    assert_eq!(err.error_kind, "limit_denied");
    assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn gateway_executes_tool_turns_without_caching_and_preserves_unknown_cost() {
    let provider = Arc::new(MockCloudProvider::with_tools());
    let policy = Arc::new(DistributedPolicy::default());
    policy.ingest_snapshot(&valid_policy_snapshot()).unwrap();
    let svc = CloudGatewayService::new(CloudGatewayConfig::default(), provider.clone(), policy);

    let mut req = base_req();
    req.tools_json = r#"[{"type":"function","function":{"name":"filesystem_read_file","description":"read","parameters":{}}}]"#.into();

    let mut out1 = Vec::new();
    svc.handle_request(&req, &mut |c| {
        out1.push(c);
        Ok(())
    })
    .await
    .expect("chamada 1 ok");
    assert_eq!(out1.len(), 1);
    assert_eq!(out1[0].finish_reason, cloud_finish_reason::TOOL_CALLS);
    assert!(!out1[0].cost_known);
    assert!(out1[0].tool_calls_json.contains("filesystem_read_file"));

    // Segunda chamada com tools NAO deve bater em cache
    let mut out2 = Vec::new();
    svc.handle_request(&req, &mut |c| {
        out2.push(c);
        Ok(())
    })
    .await
    .expect("chamada 2 ok");
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn gateway_caches_deterministic_non_tool_calls_and_opens_circuit_on_5xx() {
    let provider = Arc::new(MockCloudProvider::ok());
    let policy = Arc::new(DistributedPolicy::default());
    policy.ingest_snapshot(&valid_policy_snapshot()).unwrap();
    let svc = CloudGatewayService::new(CloudGatewayConfig::default(), provider.clone(), policy);

    svc.handle_request(&base_req(), &mut |_| Ok(()))
        .await
        .expect("call 1");
    svc.handle_request(&base_req(), &mut |_| Ok(()))
        .await
        .expect("call 2 cached");
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
    assert_eq!(svc.metrics().cache_hits.load(Ordering::Relaxed), 1);

    // Circuit breaker abre apos 2 falhas 503
    let bad_provider = Arc::new(MockCloudProvider::failing(503));
    let policy2 = Arc::new(DistributedPolicy::default());
    policy2.ingest_snapshot(&valid_policy_snapshot()).unwrap();
    let svc2 = CloudGatewayService::new(
        CloudGatewayConfig {
            circuit_breaker: CircuitBreakerConfig {
                failure_threshold: 2,
                recovery_timeout: Duration::from_secs(60),
            },
            ..CloudGatewayConfig::default()
        },
        bad_provider.clone(),
        policy2,
    );

    assert!(svc2
        .handle_request(&base_req(), &mut |_| Ok(()))
        .await
        .is_err());
    assert!(svc2
        .handle_request(&base_req(), &mut |_| Ok(()))
        .await
        .is_err());
    let third = svc2
        .handle_request(&base_req(), &mut |_| Ok(()))
        .await
        .expect_err("circuit deve estar aberto");
    assert_eq!(third.error_kind, "circuit_open");
    assert_eq!(svc2.status().circuit_state, "open");
    assert!(!svc2.status().ready);
}
