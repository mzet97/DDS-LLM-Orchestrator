//! Descoberta de capacidades e congelamento experimental (REQ-MODEL-001/002).
//!
//! Contrato REAL verificado em 2026-12-09 contra os endpoints públicos do
//! OpenRouter (metadados gratuitos, sem inferência):
//!
//! - `GET /api/v1/models` → `{"data": [ {id, name, context_length, pricing,
//!   supported_parameters, ...} ]}`
//! - `GET /api/v1/models/{author}/{slug}/endpoints` → `{"data": {id, name,
//!   architecture, "endpoints": [ {name, model_id, provider_name, tag,
//!   context_length, max_completion_tokens, max_prompt_tokens, pricing,
//!   supported_parameters, status, quantization, ...} ]}}`
//!
//! Um modelo pode ter DEZENAS de endpoints (48 medidos para `z-ai/glm-5.3`),
//! com preços e limites diferentes: por isso as capacidades guardam a LISTA de
//! endpoints e o lockfile só fixa um endpoint quando o autor escolher.
//!
//! Campo ausente é `None` (desconhecido); **nunca** é inventado. A API não
//! informa URL de endpoint — `endpoint_url` permanece `None`. Preços ficam
//! como string bruta; a conversão para micro-USD é do ledger.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Um endpoint (provedor) de um modelo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndpointInfo {
    pub provider_name: Option<String>,
    /// Tag do provedor (ex.: `wafer/us`).
    pub tag: Option<String>,
    /// Nome do endpoint como a API o identifica.
    pub name: Option<String>,
    /// URL do endpoint — **não informada pela API**; permanece `None`.
    pub endpoint_url: Option<String>,
    pub context_length: Option<u64>,
    pub max_completion_tokens: Option<u64>,
    pub max_prompt_tokens: Option<u64>,
    pub price_input: Option<String>,
    pub price_output: Option<String>,
    pub price_cache_read: Option<String>,
    pub supported_parameters: Option<Vec<String>>,
    pub status: Option<i64>,
    pub quantization: Option<String>,
}

/// Capacidades de um modelo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCapabilities {
    pub requested_id: String,
    pub resolved_id: Option<String>,
    pub context_length: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub max_input_tokens: Option<u64>,
    pub price_input: Option<String>,
    pub price_output: Option<String>,
    pub price_reasoning: Option<String>,
    pub price_cache_read: Option<String>,
    pub supported_parameters: Option<Vec<String>>,
    /// Derivado de `supported_parameters` (campo `structured_outputs`).
    pub supports_structured_outputs: Option<bool>,
    /// A API não expõe booleano de JSON Schema estrito: permanece `None`.
    pub supports_strict_json_schema: Option<bool>,
    /// Endpoints descobertos (vazio quando a consulta é só `/models`).
    #[serde(default)]
    pub endpoints: Vec<EndpointInfo>,
    pub discovered_at_unix_ns: u64,
    pub source: String,
}

fn as_u64(value: Option<&serde_json::Value>) -> Option<u64> {
    value.and_then(serde_json::Value::as_u64)
}

fn as_i64(value: Option<&serde_json::Value>) -> Option<i64> {
    value.and_then(serde_json::Value::as_i64)
}

fn as_str(value: Option<&serde_json::Value>) -> Option<String> {
    value.and_then(|v| v.as_str().map(str::to_string))
}

fn as_string_list(value: Option<&serde_json::Value>) -> Option<Vec<String>> {
    value.and_then(serde_json::Value::as_array).map(|arr| {
        arr.iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect()
    })
}

fn structured_outputs_from(params: &Option<Vec<String>>) -> Option<bool> {
    params
        .as_ref()
        .map(|p| p.iter().any(|x| x == "structured_outputs"))
}

/// Converte UMA entrada de `GET /api/v1/models`.
pub fn capabilities_from_model_entry(
    entry: &serde_json::Value,
    now_ns: u64,
) -> Option<ModelCapabilities> {
    let id = as_str(entry.get("id"))?;
    let pricing = entry.get("pricing");
    let supported = as_string_list(entry.get("supported_parameters"));
    Some(ModelCapabilities {
        requested_id: id.clone(),
        resolved_id: as_str(entry.get("canonical_slug")).or(Some(id)),
        context_length: as_u64(entry.get("context_length")),
        max_output_tokens: as_u64(entry.get("max_completion_tokens")),
        max_input_tokens: as_u64(entry.get("max_input_tokens")),
        price_input: pricing.and_then(|p| as_str(p.get("prompt"))),
        price_output: pricing.and_then(|p| as_str(p.get("completion"))),
        price_reasoning: pricing.and_then(|p| as_str(p.get("internal_reasoning"))),
        price_cache_read: pricing.and_then(|p| as_str(p.get("input_cache_read"))),
        supports_structured_outputs: structured_outputs_from(&supported),
        supported_parameters: supported,
        supports_strict_json_schema: None,
        endpoints: vec![],
        discovered_at_unix_ns: now_ns,
        source: "openrouter:/api/v1/models".to_string(),
    })
}

/// Converte a resposta de `GET /api/v1/models` (`{"data": [...]}`).
pub fn parse_models_response(json: &serde_json::Value, now_ns: u64) -> Vec<ModelCapabilities> {
    json.get("data")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| capabilities_from_model_entry(entry, now_ns))
        .collect()
}

fn endpoint_from_value(value: &serde_json::Value) -> EndpointInfo {
    let pricing = value.get("pricing");
    EndpointInfo {
        provider_name: as_str(value.get("provider_name")),
        tag: as_str(value.get("tag")),
        name: as_str(value.get("name")),
        endpoint_url: None,
        context_length: as_u64(value.get("context_length")),
        max_completion_tokens: as_u64(value.get("max_completion_tokens")),
        max_prompt_tokens: as_u64(value.get("max_prompt_tokens")),
        price_input: pricing.and_then(|p| as_str(p.get("prompt"))),
        price_output: pricing.and_then(|p| as_str(p.get("completion"))),
        price_cache_read: pricing.and_then(|p| as_str(p.get("input_cache_read"))),
        supported_parameters: as_string_list(value.get("supported_parameters")),
        status: as_i64(value.get("status")),
        quantization: as_str(value.get("quantization")),
    }
}

/// Converte a resposta de `GET /api/v1/models/{author}/{slug}/endpoints`
/// (`{"data": {"endpoints": [...]}}`). Os agregados são o MAIOR valor entre os
/// endpoints; o preço é o do primeiro endpoint e serve só como referência — o
/// ledger usa limite conservador.
pub fn parse_endpoints_response(
    json: &serde_json::Value,
    requested_id: &str,
    now_ns: u64,
) -> Option<ModelCapabilities> {
    let data = json.get("data")?;
    let endpoints: Vec<EndpointInfo> = data
        .get("endpoints")
        .and_then(serde_json::Value::as_array)
        .map(|arr| arr.iter().map(endpoint_from_value).collect())
        .unwrap_or_default();
    if endpoints.is_empty() {
        return None;
    }
    let first = &endpoints[0];
    let supported = first.supported_parameters.clone();
    Some(ModelCapabilities {
        requested_id: requested_id.to_string(),
        resolved_id: as_str(data.get("id")).or_else(|| Some(requested_id.to_string())),
        context_length: endpoints.iter().filter_map(|e| e.context_length).max(),
        max_output_tokens: endpoints
            .iter()
            .filter_map(|e| e.max_completion_tokens)
            .max(),
        max_input_tokens: endpoints.iter().filter_map(|e| e.max_prompt_tokens).max(),
        price_input: first.price_input.clone(),
        price_output: first.price_output.clone(),
        price_reasoning: None,
        price_cache_read: first.price_cache_read.clone(),
        supports_structured_outputs: structured_outputs_from(&supported),
        supported_parameters: supported,
        supports_strict_json_schema: None,
        endpoints,
        discovered_at_unix_ns: now_ns,
        source: format!("openrouter:/api/v1/models/{requested_id}/endpoints"),
    })
}

/// Critérios de seleção de endpoint (SDD §13): compatibilidade, limites,
/// structured outputs, streaming, preço, disponibilidade e estabilidade.
/// **Nunca** apenas o menor preço.
#[derive(Debug, Clone, Default)]
pub struct EndpointCriteria {
    /// Parâmetros que o endpoint precisa suportar (ex.: `max_tokens`,
    /// `structured_outputs`).
    pub required_parameters: Vec<String>,
    /// Teto mínimo de tokens de saída exigido pela condição experimental.
    pub min_max_output_tokens: Option<u64>,
    /// Janela mínima de contexto exigida.
    pub min_context_length: Option<u64>,
}

/// Seleciona UM endpoint determinístico entre os descobertos.
///
/// Regras, em ordem:
/// 1. apenas endpoints disponíveis (`status == 0`, quando informado);
/// 2. precisa suportar todos os parâmetros exigidos;
/// 3. `max_completion_tokens` e `context_length` precisam atender os mínimos;
/// 4. entre os restantes, prefere o MAIOR `max_completion_tokens` (capacidade);
/// 5. desempate pelo MENOR preço de saída;
/// 6. desempate final pelo nome do provedor (determinístico).
pub fn select_endpoint<'a>(
    endpoints: &'a [EndpointInfo],
    criteria: &EndpointCriteria,
) -> Option<&'a EndpointInfo> {
    let mut candidates: Vec<&EndpointInfo> = endpoints
        .iter()
        .filter(|e| e.status.map(|s| s == 0).unwrap_or(true))
        .filter(|e| {
            criteria.required_parameters.iter().all(|p| {
                e.supported_parameters
                    .as_ref()
                    .map(|sp| sp.iter().any(|x| x == p))
                    .unwrap_or(false)
            })
        })
        .filter(|e| {
            criteria
                .min_max_output_tokens
                .map(|min| e.max_completion_tokens.map(|v| v >= min).unwrap_or(false))
                .unwrap_or(true)
        })
        .filter(|e| {
            criteria
                .min_context_length
                .map(|min| e.context_length.map(|v| v >= min).unwrap_or(false))
                .unwrap_or(true)
        })
        .collect();

    candidates.sort_by(|a, b| {
        let cap_a = a.max_completion_tokens.unwrap_or(0);
        let cap_b = b.max_completion_tokens.unwrap_or(0);
        cap_b
            .cmp(&cap_a)
            .then_with(|| {
                let pa = a
                    .price_output
                    .as_deref()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(f64::MAX);
                let pb = b
                    .price_output
                    .as_deref()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(f64::MAX);
                pa.partial_cmp(&pb).unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| {
                a.provider_name
                    .as_deref()
                    .unwrap_or("")
                    .cmp(b.provider_name.as_deref().unwrap_or(""))
            })
    });
    candidates.first().copied()
}

/// Roteamento fixado para um endpoint (tag do provedor): sem fallback.
pub fn pinned_routing(endpoint_tag: &str) -> crate::client::ProviderRouting {
    crate::client::ProviderRouting {
        require_parameters: Some(true),
        allow_fallbacks: Some(false),
        only: Some(vec![endpoint_tag.to_string()]),
        order: Some(vec![endpoint_tag.to_string()]),
    }
}

/// Entrada do lockfile experimental.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockEntry {
    pub role: String,
    pub requested_id: String,
    pub resolved_id: String,
    /// Endpoint fixado (tag do provedor). `None` enquanto o autor não escolher.
    pub pinned_endpoint_tag: Option<String>,
    /// Provedor do endpoint fixado.
    #[serde(default)]
    pub provider_slug: Option<String>,
    /// Política de fallback congelada (`no-fallback` na campanha).
    #[serde(default)]
    pub fallback_policy: Option<String>,
    /// Revisão do catálogo usada na seleção.
    #[serde(default)]
    pub catalog_revision: Option<u32>,
    /// Justificativa da seleção (critérios aplicados).
    #[serde(default)]
    pub selection_rationale: Option<String>,
    pub routing_policy: String,
    #[serde(default)]
    pub capabilities: Option<ModelCapabilities>,
}

/// Lockfile do catálogo experimental (REQ-MODEL-002).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentalLockfile {
    pub schema: String,
    pub revision: u32,
    pub created_at_unix_ns: u64,
    pub catalog_path: String,
    pub catalog_hash: String,
    pub allow_model_fallback: bool,
    pub allow_cross_tier_fallback: bool,
    pub entries: Vec<LockEntry>,
    /// SHA-256 do lockfile com este campo vazio.
    pub hash: String,
}

impl ExperimentalLockfile {
    pub const SCHEMA: &'static str = "experimental-lock.v1";

    pub fn compute_hash(&self) -> String {
        let mut canonical = self.clone();
        canonical.hash = String::new();
        let json = serde_json::to_string(&canonical).expect("lockfile serializavel");
        let mut out = String::with_capacity(64);
        for b in Sha256::digest(json.as_bytes()) {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }

    pub fn sealed(mut self) -> Self {
        self.hash = self.compute_hash();
        self
    }

    /// Valida o congelamento de endpoint: a tag fixada precisa existir entre
    /// os endpoints descobertos e o fallback precisa estar desligado.
    pub fn validate_pinned(&self) -> Result<(), LockError> {
        for entry in &self.entries {
            let Some(tag) = entry.pinned_endpoint_tag.as_deref() else {
                return Err(LockError::EndpointNotPinned(entry.role.clone()));
            };
            if entry.fallback_policy.as_deref() != Some("no-fallback") {
                return Err(LockError::FallbackAllowed);
            }
            let caps = entry
                .capabilities
                .as_ref()
                .ok_or_else(|| LockError::EndpointNotPinned(entry.role.clone()))?;
            if !caps.endpoints.iter().any(|e| e.tag.as_deref() == Some(tag)) {
                return Err(LockError::PinnedEndpointNotFound {
                    role: entry.role.clone(),
                    tag: tag.to_string(),
                });
            }
        }
        Ok(())
    }

    pub fn verify(&self) -> Result<(), LockError> {
        if self.schema != Self::SCHEMA {
            return Err(LockError::Schema(self.schema.clone()));
        }
        if self.hash != self.compute_hash() {
            return Err(LockError::HashMismatch);
        }
        if self.allow_model_fallback || self.allow_cross_tier_fallback {
            return Err(LockError::FallbackAllowed);
        }
        for entry in &self.entries {
            if entry.requested_id.starts_with('~') && entry.resolved_id.starts_with('~') {
                return Err(LockError::UnresolvedAlias(entry.role.clone()));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LockError {
    #[error("schema inesperado: {0}")]
    Schema(String),
    #[error("hash do lockfile nao confere")]
    HashMismatch,
    #[error("fallback entre modelos/tiers deve estar desabilitado no congelamento")]
    FallbackAllowed,
    #[error("alias movel nao resolvido no papel {0}")]
    UnresolvedAlias(String),
    #[error("endpoint nao fixado no papel {0}")]
    EndpointNotPinned(String),
    #[error("endpoint fixado {tag} nao existe entre os descobertos no papel {role}")]
    PinnedEndpointNotFound { role: String, tag: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_700_000_000_000_000_000;

    #[test]
    fn model_entry_maps_known_fields_and_keeps_unknown_as_none() {
        let entry = json!({
            "id": "z-ai/glm-5.3",
            "context_length": 131_072,
            "pricing": { "prompt": "0.0000012", "completion": "0.0000036" },
            "supported_parameters": ["temperature", "structured_outputs"]
        });
        let caps = capabilities_from_model_entry(&entry, NOW).expect("id presente");
        assert_eq!(caps.requested_id, "z-ai/glm-5.3");
        assert_eq!(caps.context_length, Some(131_072));
        assert_eq!(caps.price_input.as_deref(), Some("0.0000012"));
        assert_eq!(caps.supports_structured_outputs, Some(true));
        assert_eq!(caps.max_output_tokens, None);
        assert_eq!(caps.supports_strict_json_schema, None);
        assert!(caps.endpoints.is_empty());
    }

    #[test]
    fn entry_without_id_is_discarded() {
        assert!(capabilities_from_model_entry(&json!({"name": "x"}), NOW).is_none());
    }

    #[test]
    fn models_response_parses_the_data_array() {
        let body = json!({"data": [{"id": "a/b"}, {"id": "c/d"}]});
        let caps = parse_models_response(&body, NOW);
        assert_eq!(caps.len(), 2);
        assert_eq!(caps[1].requested_id, "c/d");
    }

    #[test]
    fn endpoints_response_reads_data_endpoints_and_never_invents_a_url() {
        let body = json!({
            "data": {
                "id": "z-ai/glm-5.3",
                "endpoints": [
                    {
                        "name": "Wafer | z-ai/glm-5.3",
                        "provider_name": "Wafer",
                        "tag": "wafer/us",
                        "context_length": 1_048_576,
                        "max_completion_tokens": 943_718,
                        "max_prompt_tokens": null,
                        "pricing": {"prompt": "0.0000000697", "completion": "0.0000014"},
                        "supported_parameters": ["max_tokens", "structured_outputs"],
                        "status": 0,
                        "quantization": "fp4"
                    },
                    {
                        "name": "Outro | z-ai/glm-5.3",
                        "provider_name": "Outro",
                        "tag": "outro/us",
                        "context_length": 262_144,
                        "max_completion_tokens": 32_768,
                        "pricing": {"prompt": "0.0000001", "completion": "0.000002"},
                        "supported_parameters": ["max_tokens"],
                        "status": 0
                    }
                ]
            }
        });
        let caps = parse_endpoints_response(&body, "z-ai/glm-5.3", NOW).expect("endpoints");
        assert_eq!(caps.endpoints.len(), 2);
        assert_eq!(caps.endpoints[0].provider_name.as_deref(), Some("Wafer"));
        assert_eq!(caps.endpoints[0].tag.as_deref(), Some("wafer/us"));
        assert_eq!(caps.endpoints[0].endpoint_url, None);
        assert_eq!(caps.endpoints[1].quantization, None);
        assert_eq!(caps.context_length, Some(1_048_576));
        assert_eq!(caps.max_output_tokens, Some(943_718));
        assert_eq!(caps.max_input_tokens, None);
        assert_eq!(caps.supports_structured_outputs, Some(true));
    }

    #[test]
    fn endpoints_response_without_endpoints_is_none() {
        assert!(parse_endpoints_response(&json!({"data": {"id": "x"}}), "x", NOW).is_none());
    }

    fn lock(entries: Vec<LockEntry>) -> ExperimentalLockfile {
        ExperimentalLockfile {
            schema: ExperimentalLockfile::SCHEMA.to_string(),
            revision: 1,
            created_at_unix_ns: NOW,
            catalog_path: "config/models.openrouter.toml".to_string(),
            catalog_hash: "abc".to_string(),
            allow_model_fallback: false,
            allow_cross_tier_fallback: false,
            entries,
            hash: String::new(),
        }
        .sealed()
    }

    fn entry(role: &str, requested: &str, resolved: &str) -> LockEntry {
        LockEntry {
            role: role.to_string(),
            requested_id: requested.to_string(),
            resolved_id: resolved.to_string(),
            pinned_endpoint_tag: None,
            provider_slug: None,
            fallback_policy: None,
            catalog_revision: None,
            selection_rationale: None,
            routing_policy: "no-cross-tier-fallback".to_string(),
            capabilities: None,
        }
    }

    fn ep(tag: &str, provider: &str, max_out: u64, price: &str, params: &[&str]) -> EndpointInfo {
        EndpointInfo {
            provider_name: Some(provider.to_string()),
            tag: Some(tag.to_string()),
            name: None,
            endpoint_url: None,
            context_length: Some(1_000_000),
            max_completion_tokens: Some(max_out),
            max_prompt_tokens: None,
            price_input: Some("0.0000001".to_string()),
            price_output: Some(price.to_string()),
            price_cache_read: None,
            supported_parameters: Some(params.iter().map(|s| s.to_string()).collect()),
            status: Some(0),
            quantization: None,
        }
    }

    /// A seleção NÃO é pelo menor preço: capacidade e parâmetros vêm primeiro.
    #[test]
    fn selection_prefers_capability_then_price_then_provider() {
        let endpoints = vec![
            ep("barato/us", "Barato", 4_096, "0.0000001", &["max_tokens"]),
            ep(
                "capaz/us",
                "Capaz",
                32_768,
                "0.0000020",
                &["max_tokens", "structured_outputs"],
            ),
            ep(
                "medio/us",
                "Medio",
                32_768,
                "0.0000010",
                &["max_tokens", "structured_outputs"],
            ),
        ];
        let criteria = EndpointCriteria {
            required_parameters: vec!["structured_outputs".to_string()],
            min_max_output_tokens: Some(8_192),
            min_context_length: None,
        };
        let chosen = select_endpoint(&endpoints, &criteria).expect("endpoint");
        assert_eq!(chosen.tag.as_deref(), Some("medio/us"));
    }

    #[test]
    fn selection_ignores_unavailable_endpoints() {
        let mut down = ep("fora/us", "Fora", 65_536, "0.0000001", &["max_tokens"]);
        down.status = Some(1);
        let endpoints = vec![down, ep("ok/us", "Ok", 8_192, "0.0000010", &["max_tokens"])];
        let chosen = select_endpoint(&endpoints, &EndpointCriteria::default()).expect("endpoint");
        assert_eq!(chosen.tag.as_deref(), Some("ok/us"));
    }

    #[test]
    fn selection_returns_none_when_no_endpoint_meets_the_criteria() {
        let endpoints = vec![ep("a/us", "A", 1_024, "0.0000001", &["max_tokens"])];
        let criteria = EndpointCriteria {
            required_parameters: vec!["structured_outputs".to_string()],
            min_max_output_tokens: None,
            min_context_length: None,
        };
        assert!(select_endpoint(&endpoints, &criteria).is_none());
    }

    #[test]
    fn pinned_routing_disables_fallback_and_pins_the_tag() {
        let r = pinned_routing("wafer/us");
        assert_eq!(r.allow_fallbacks, Some(false));
        assert_eq!(r.require_parameters, Some(true));
        assert_eq!(r.only.as_deref(), Some(&["wafer/us".to_string()][..]));
        assert_eq!(r.order.as_deref(), Some(&["wafer/us".to_string()][..]));
    }

    #[test]
    fn validate_pinned_requires_existing_tag_and_no_fallback() {
        let caps = ModelCapabilities {
            requested_id: "z-ai/glm-5.3".into(),
            resolved_id: Some("z-ai/glm-5.3".into()),
            context_length: None,
            max_output_tokens: None,
            max_input_tokens: None,
            price_input: None,
            price_output: None,
            price_reasoning: None,
            price_cache_read: None,
            supported_parameters: None,
            supports_structured_outputs: None,
            supports_strict_json_schema: None,
            endpoints: vec![ep(
                "wafer/us",
                "Wafer",
                32_768,
                "0.0000014",
                &["max_tokens"],
            )],
            discovered_at_unix_ns: NOW,
            source: "teste".into(),
        };
        let mut e = entry("tier.medium", "z-ai/glm-5.3", "z-ai/glm-5.3");
        e.capabilities = Some(caps.clone());
        e.pinned_endpoint_tag = Some("wafer/us".into());
        e.fallback_policy = Some("no-fallback".into());

        let ok = lock(vec![e.clone()]);
        assert!(ok.validate_pinned().is_ok());

        let mut wrong_tag = e.clone();
        wrong_tag.pinned_endpoint_tag = Some("nao-existe/us".into());
        assert!(matches!(
            lock(vec![wrong_tag]).validate_pinned(),
            Err(LockError::PinnedEndpointNotFound { .. })
        ));

        let mut fallback = e.clone();
        fallback.fallback_policy = Some("allow".into());
        assert_eq!(
            lock(vec![fallback]).validate_pinned(),
            Err(LockError::FallbackAllowed)
        );

        let mut unpinned = e;
        unpinned.pinned_endpoint_tag = None;
        assert!(matches!(
            lock(vec![unpinned]).validate_pinned(),
            Err(LockError::EndpointNotPinned(_))
        ));
    }

    #[test]
    fn lockfile_seals_and_verifies() {
        let l = lock(vec![entry("tier.medium", "z-ai/glm-5.3", "z-ai/glm-5.3")]);
        assert_eq!(l.hash.len(), 64);
        assert!(l.verify().is_ok());
    }

    #[test]
    fn lockfile_detects_mutation() {
        let mut l = lock(vec![entry("tier.medium", "z-ai/glm-5.3", "z-ai/glm-5.3")]);
        l.entries[0].resolved_id = "outro/modelo".to_string();
        assert_eq!(l.verify(), Err(LockError::HashMismatch));
    }

    #[test]
    fn lockfile_rejects_fallback_and_unresolved_alias() {
        let mut l = lock(vec![entry(
            "tier.ultra",
            "~google/gemini-carbon-latest",
            "google/gemini-4-carbon",
        )]);
        assert!(l.verify().is_ok());
        l.allow_cross_tier_fallback = true;
        l = l.sealed();
        assert_eq!(l.verify(), Err(LockError::FallbackAllowed));

        let unresolved = lock(vec![entry(
            "tier.ultra",
            "~google/gemini-carbon-latest",
            "~google/gemini-carbon-latest",
        )]);
        assert_eq!(
            unresolved.verify(),
            Err(LockError::UnresolvedAlias("tier.ultra".into()))
        );
    }
}
