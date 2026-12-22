//! Serviço do Cloud Inference Plane (`CloudGatewayService`).
//!
//! Núcleo puro (testável sem DDS) que aplica:
//! 1. Validação de constraint (`CLOUD_ONLY` / `ANY`; recusa `LOCAL_ONLY`);
//! 2. Governança distribuída **fail-closed** (`policy_engine::DistributedPolicy`);
//! 3. Circuit breaker (`failover::CircuitBreaker`);
//! 4. Rate limiting (token bucket);
//! 5. Limite de concorrência (`Semaphore`) + contagem de slots ativos;
//! 6. Cache FNV-1a seguro (desabilitado em streaming, `tools` ou `temperature > 0`);
//! 7. Execução via `CloudInferenceProvider` (OpenRouter / mock) + `CloudProviderStatus`.

use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;

use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult, CloudProviderStatus,
};
use policy_engine::{DistributedPolicy, DistributedPolicyDecision};
use tokio::sync::Semaphore;

use crate::failover::{CircuitBreaker, CircuitBreakerConfig, HealthStatus};
use crate::providers::{now_ns, ChunkSink, CloudInferenceProvider};
use crate::{GatewayMetrics, ProviderConstraint, RateLimiter};

/// Configuração do serviço `CloudGatewayService`.
#[derive(Debug, Clone)]
pub struct CloudGatewayConfig {
    pub gateway_id: String,
    pub num_workers: usize,
    pub rate_limit_rps: u32,
    pub cache_size: usize,
    pub circuit_breaker: CircuitBreakerConfig,
}

impl Default for CloudGatewayConfig {
    fn default() -> Self {
        Self {
            gateway_id: "llm-gateway-01".to_string(),
            num_workers: 16,
            rate_limit_rps: 64,
            cache_size: 256,
            circuit_breaker: CircuitBreakerConfig::default(),
        }
    }
}

struct CloudCache {
    entries: dashmap::DashMap<String, (u64, CloudInferenceResult), ahash::RandomState>,
    clock: AtomicU64,
    max_size: usize,
}

impl CloudCache {
    fn new(max_size: usize) -> Self {
        Self {
            entries: dashmap::DashMap::with_hasher(ahash::RandomState::default()),
            clock: AtomicU64::new(0),
            max_size,
        }
    }

    fn get(&self, key: &str) -> Option<CloudInferenceResult> {
        self.entries.get(key).map(|e| e.value().1.clone())
    }

    fn insert(&self, key: String, value: CloudInferenceResult) {
        if self.max_size == 0 {
            return;
        }
        if self.entries.len() >= self.max_size {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|e| e.value().0)
                .map(|e| e.key().clone());
            if let Some(k) = oldest {
                self.entries.remove(&k);
            }
        }
        let seq = self.clock.fetch_add(1, Ordering::Relaxed);
        self.entries.insert(key, (seq, value));
    }
}

fn cloud_cache_key(req: &CloudInferenceRequest) -> Option<String> {
    if req.stream || !req.tools_json.trim().is_empty() || req.temperature > 0.0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(64 + req.model_name.len() + req.messages_json.len());
    for field in [
        req.provider_constraint.as_bytes(),
        req.model_name.as_bytes(),
        req.messages_json.as_bytes(),
    ] {
        bytes.extend_from_slice(&(field.len() as u64).to_le_bytes());
        bytes.extend_from_slice(field);
    }
    Some(format!("cllm-{:016x}", dds_dataspace::fnv1a64(&bytes)))
}

struct SlotCounterGuard<'a> {
    processing: &'a AtomicI32,
}

impl<'a> SlotCounterGuard<'a> {
    fn enter(processing: &'a AtomicI32) -> Self {
        processing.fetch_add(1, Ordering::Relaxed);
        Self { processing }
    }
}

impl Drop for SlotCounterGuard<'_> {
    fn drop(&mut self) {
        self.processing.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Serviço completo do Cloud Inference Plane.
pub struct CloudGatewayService {
    gateway_id: String,
    max_workers: i32,
    processing: AtomicI32,
    provider: Arc<dyn CloudInferenceProvider>,
    policy: Arc<DistributedPolicy>,
    worker_semaphore: Arc<Semaphore>,
    rate_limiter: Arc<RateLimiter>,
    circuit_breaker: Arc<CircuitBreaker>,
    cache: CloudCache,
    metrics: Arc<GatewayMetrics>,
}

impl CloudGatewayService {
    pub fn new(
        cfg: CloudGatewayConfig,
        provider: Arc<dyn CloudInferenceProvider>,
        policy: Arc<DistributedPolicy>,
    ) -> Self {
        let workers = cfg.num_workers.max(1);
        let max_workers = i32::try_from(workers).unwrap_or(i32::MAX);
        Self {
            gateway_id: cfg.gateway_id,
            max_workers,
            processing: AtomicI32::new(0),
            provider,
            policy,
            worker_semaphore: Arc::new(Semaphore::new(workers)),
            rate_limiter: Arc::new(RateLimiter::new(
                cfg.rate_limit_rps.max(1),
                f64::from(cfg.rate_limit_rps.max(1)),
            )),
            circuit_breaker: Arc::new(cfg.circuit_breaker.build()),
            cache: CloudCache::new(cfg.cache_size),
            metrics: Arc::new(GatewayMetrics::new()),
        }
    }

    pub fn policy(&self) -> &Arc<DistributedPolicy> {
        &self.policy
    }

    pub fn metrics(&self) -> &Arc<GatewayMetrics> {
        &self.metrics
    }

    pub fn status(&self) -> CloudProviderStatus {
        let busy = self.processing.load(Ordering::Relaxed).max(0);
        let idle = (self.max_workers - busy).max(0);
        let health = self.circuit_breaker.health();
        let circuit_state = match health {
            HealthStatus::Healthy => "closed",
            HealthStatus::Degraded => "half_open",
            HealthStatus::Unavailable => "open",
        };
        let ready = self.policy.active_version().is_some() && health != HealthStatus::Unavailable;
        CloudProviderStatus {
            gateway_id: self.gateway_id.clone(),
            provider: self.provider.provider_name().to_string(),
            slots_idle: idle,
            slots_processing: busy,
            circuit_state: circuit_state.to_string(),
            ready,
            updated_at_ns: now_ns(),
        }
    }

    /// Processa uma `CloudInferenceRequest` de ponta a ponta (fail-closed).
    pub async fn handle_request(
        &self,
        request: &CloudInferenceRequest,
        sink: ChunkSink<'_>,
    ) -> Result<(), CloudInferenceError> {
        self.metrics.total_requests.fetch_add(1, Ordering::Relaxed);

        // 1. Constraint: o Cloud Inference Plane só atende CLOUD_ONLY ou ANY.
        let constraint = ProviderConstraint::try_from(request.provider_constraint.as_str())
            .map_err(|e| {
                self.metrics.errors.fetch_add(1, Ordering::Relaxed);
                self.gw_error(
                    &request.request_id,
                    400,
                    "invalid_constraint",
                    &e.to_string(),
                    false,
                )
            })?;
        if constraint == ProviderConstraint::LocalOnly {
            self.metrics.errors.fetch_add(1, Ordering::Relaxed);
            return Err(self.gw_error(
                &request.request_id,
                400,
                "local_only_rejected",
                "Cloud Inference Plane nao aceita provider_constraint=LOCAL_ONLY",
                false,
            ));
        }

        // 2. Governança distribuída fail-closed (antes de qualquer cache ou rede).
        match self
            .policy
            .evaluate_cloud_request(request, self.provider.provider_name())
        {
            DistributedPolicyDecision::Allowed { .. } => {}
            DistributedPolicyDecision::Denied { reason } => {
                self.metrics.errors.fetch_add(1, Ordering::Relaxed);
                return Err(self.gw_error(
                    &request.request_id,
                    403,
                    reason.as_str(),
                    &format!("politica negou requisicao ({})", reason.as_str()),
                    false,
                ));
            }
        }

        // 3. Cache determinístico (apenas não-streaming, sem tools, temperature == 0).
        let cache_key = cloud_cache_key(request);
        if let Some(key) = cache_key.as_deref() {
            if let Some(mut cached) = self.cache.get(key) {
                self.metrics.cache_hits.fetch_add(1, Ordering::Relaxed);
                cached.request_id = request.request_id.clone();
                cached.emitted_at_ns = now_ns();
                sink(cached).map_err(|e| {
                    self.gw_error(&request.request_id, 500, "dds_publish", &e, false)
                })?;
                return Ok(());
            }
        }

        // 4. Rate limiter (antes do breaker para não vazar sonda half-open).
        if !self.rate_limiter.try_acquire() {
            self.metrics.rate_limited.fetch_add(1, Ordering::Relaxed);
            return Err(self.gw_error(
                &request.request_id,
                429,
                "rate_limited",
                "gateway saturado, tente novamente",
                true,
            ));
        }

        // 5. Semáforo de concorrência + contador de slots.
        let _permit = self.worker_semaphore.acquire().await.map_err(|e| {
            self.metrics.errors.fetch_add(1, Ordering::Relaxed);
            self.gw_error(
                &request.request_id,
                503,
                "semaphore_closed",
                &e.to_string(),
                true,
            )
        })?;
        let _slot = SlotCounterGuard::enter(&self.processing);

        // 6. Circuit breaker (sempre pareado com record_success / record_failure).
        if !self.circuit_breaker.is_available() {
            self.metrics.errors.fetch_add(1, Ordering::Relaxed);
            return Err(self.gw_error(
                &request.request_id,
                503,
                "circuit_open",
                "circuit breaker aberto para o provedor cloud",
                true,
            ));
        }

        // 7. Despacho ao provedor cloud.
        let mut cache_candidate: Option<CloudInferenceResult> = None;
        let result = self
            .provider
            .execute_cloud(request, &mut |chunk| {
                if cache_key.is_some() && chunk.is_final {
                    cache_candidate = Some(chunk.clone());
                }
                sink(chunk)
            })
            .await;

        match result {
            Ok(()) => {
                self.circuit_breaker.record_success();
                if let (Some(key), Some(item)) = (cache_key, cache_candidate) {
                    self.cache.insert(key, item);
                }
                Ok(())
            }
            Err(err) => {
                self.metrics.errors.fetch_add(1, Ordering::Relaxed);
                // Erros transitórios/upstream (5xx, 429) alimentam o circuit breaker;
                // erros de cliente/política/orçamento (4xx != 429) não derrubam o circuito,
                // mas liberam eventual sonda half-open com record_success (upstream saudável).
                if err.error_code >= 500 || err.error_code == 429 {
                    self.circuit_breaker.record_failure();
                } else {
                    self.circuit_breaker.record_success();
                }
                Err(err)
            }
        }
    }

    fn gw_error(
        &self,
        request_id: &str,
        code: i32,
        kind: &str,
        message: &str,
        retriable: bool,
    ) -> CloudInferenceError {
        CloudInferenceError {
            request_id: request_id.to_string(),
            error_code: code,
            error_kind: kind.to_string(),
            error_message: message.to_string(),
            provider: "llm-gateway".to_string(),
            retriable,
            emitted_at_ns: now_ns(),
        }
    }
}
