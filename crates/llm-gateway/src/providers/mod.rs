//! Adaptadores de provedores do Cloud Inference Plane.
//!
//! Separa o protocolo interno DDS (`CloudInferenceV2` / `LLM.*`) dos
//! adaptadores HTTP/HTTPS externos (ex.: OpenRouter), permitindo trocar ou
//! adicionar provedores sem alterar agentes ou orquestrador.

pub mod openrouter_provider;

pub use openrouter_provider::OpenRouterCloudProvider;

use dds_contract::cloud_inference::dds_llm_cloud_v2::{
    CloudInferenceError, CloudInferenceRequest, CloudInferenceResult,
};

/// Callback invocado pelo provedor para cada chunk (streaming) ou resposta
/// completa (turno não-streaming) pronta para publicação no DDS.
pub type ChunkSink<'a> = &'a mut (dyn FnMut(CloudInferenceResult) -> Result<(), String> + Send);

/// Contrato assíncrono de um adaptador de provedor cloud no `llm-gateway`.
#[async_trait::async_trait]
pub trait CloudInferenceProvider: Send + Sync {
    /// Nome canônico do provedor (usado em `policies.json` e telemetria, ex.: `"openrouter"`).
    fn provider_name(&self) -> &str;

    /// Executa a requisição cloud (streaming SSE ou turno com ferramentas) e
    /// entrega os `CloudInferenceResult` ao sink em ordem de `seq_num`.
    async fn execute_cloud(
        &self,
        request: &CloudInferenceRequest,
        sink: ChunkSink<'_>,
    ) -> Result<(), CloudInferenceError>;
}

/// Timestamp atual em nanossegundos desde UNIX_EPOCH.
pub(crate) fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}
