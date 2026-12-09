//! Política de tokens (REQ-TOKEN-001..005) — limites independentes e limite efetivo.
//!
//! Sete conceitos distintos que NÃO podem ser tratados como equivalentes:
//! janela de contexto do modelo, limite de saída do endpoint, limite solicitado
//! pela aplicação, tokens consumidos, tokens de raciocínio, orçamento agregado do
//! workflow e orçamento financeiro. Este módulo trata os três primeiros e o
//! agregado; o financeiro vive no ledger (`CLOUD_BUDGET_POLICY.md`).

/// Perfis de geração (REQ-TOKEN-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationProfile {
    Standard16k,
    Standard32k,
    Extended64k,
    Stress128k,
    /// Limite descoberto e autorizado; o valor vem do endpoint.
    ModelMax,
}

impl GenerationProfile {
    /// Limite de saída por chamada do perfil. `ModelMax` não fixa valor:
    /// depende do limite real do endpoint e da janela restante.
    pub fn max_output_tokens(self) -> Option<u32> {
        match self {
            Self::Standard16k => Some(16_384),
            Self::Standard32k => Some(32_768),
            Self::Extended64k => Some(65_536),
            Self::Stress128k => Some(131_072),
            Self::ModelMax => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard16k => "standard-16k",
            Self::Standard32k => "standard-32k",
            Self::Extended64k => "extended-64k",
            Self::Stress128k => "stress-128k",
            Self::ModelMax => "model-max",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "standard-16k" => Some(Self::Standard16k),
            "standard-32k" => Some(Self::Standard32k),
            "extended-64k" => Some(Self::Extended64k),
            "stress-128k" => Some(Self::Stress128k),
            "model-max" => Some(Self::ModelMax),
            _ => None,
        }
    }
}

/// Erros tipados da política de tokens — nunca degradar em silêncio.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenPolicyError {
    #[error("perfil de geracao desconhecido: {0}")]
    UnknownProfile(String),
    #[error(
        "limite efetivo nulo: solicitado {requested}, endpoint {endpoint_max:?}, \
         contexto disponivel {context_available}, agregado restante {aggregate_remaining:?}"
    )]
    NoEffectiveLimit {
        requested: u32,
        endpoint_max: Option<u32>,
        context_available: u32,
        aggregate_remaining: Option<u32>,
    },
    #[error(
        "teto por no {requested} nao cabe no orcamento agregado {aggregate} \
         (planner {planner} + {nodes} nos)"
    )]
    NodeLimitExceedsAggregate {
        requested: u32,
        planner: u64,
        nodes: u32,
        aggregate: u32,
    },
}

/// Entrada do cálculo do limite efetivo (REQ-TOKEN-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveLimitInput {
    /// Limite solicitado pela aplicação.
    pub requested: u32,
    /// Limite máximo de saída do endpoint (descoberta de capacidades).
    pub endpoint_max: Option<u32>,
    /// Janela de contexto do modelo.
    pub context_window: Option<u32>,
    /// Tokens de entrada já contabilizados na chamada.
    pub input_tokens: u32,
    /// Reserva protocolar (overhead de mensagens, ferramentas, schema).
    pub protocol_reserve: u32,
    /// Tokens restantes do orçamento agregado do workflow.
    pub aggregate_remaining: Option<u32>,
    /// Teto de tokens derivado do orçamento financeiro (ledger). `None`
    /// significa que não há restrição financeira conhecida — o ledger é
    /// fail-closed e, quando ausente, a chamada não deve acontecer.
    pub budget_remaining_tokens: Option<u32>,
}

/// Limite efetivo = min(solicitado, endpoint, contexto − entrada − reserva,
/// agregado restante, orçamento restante).
///
/// Rejeita (em vez de reduzir em silêncio) quando o resultado é zero.
pub fn effective_output_limit(input: &EffectiveLimitInput) -> Result<u32, TokenPolicyError> {
    let mut limit = input.requested;

    if let Some(endpoint) = input.endpoint_max {
        limit = limit.min(endpoint);
    }

    let context_available = input
        .context_window
        .map(|w| {
            w.saturating_sub(input.input_tokens)
                .saturating_sub(input.protocol_reserve)
        })
        .unwrap_or(u32::MAX);
    limit = limit.min(context_available);

    if let Some(aggregate) = input.aggregate_remaining {
        limit = limit.min(aggregate);
    }
    if let Some(budget) = input.budget_remaining_tokens {
        limit = limit.min(budget);
    }

    if limit == 0 {
        return Err(TokenPolicyError::NoEffectiveLimit {
            requested: input.requested,
            endpoint_max: input.endpoint_max,
            context_available,
            aggregate_remaining: input.aggregate_remaining,
        });
    }
    Ok(limit)
}

/// Resolve o teto de saída por nó.
///
/// - `Some(explicit)`: o teto vem da política e é **validado** contra o
///   orçamento agregado (`planner + teto × nós <= agregado`). Se não couber,
///   a compilação falha — nunca reduzir silenciosamente o limite de um braço.
/// - `None`: derivação legada `(agregado − planner) / nós`, preservada para
///   compatibilidade com as políticas antigas.
pub fn resolve_node_limit(
    explicit: Option<u32>,
    aggregate: u32,
    planner_tokens: u64,
    nodes: u32,
) -> Result<u32, TokenPolicyError> {
    let nodes = nodes.max(1);
    match explicit {
        Some(requested) => {
            if requested == 0 {
                return Err(TokenPolicyError::NoEffectiveLimit {
                    requested,
                    endpoint_max: None,
                    context_available: 0,
                    aggregate_remaining: Some(aggregate),
                });
            }
            let needed = u64::from(requested)
                .saturating_mul(u64::from(nodes))
                .saturating_add(planner_tokens);
            if needed > u64::from(aggregate) {
                return Err(TokenPolicyError::NodeLimitExceedsAggregate {
                    requested,
                    planner: planner_tokens,
                    nodes,
                    aggregate,
                });
            }
            Ok(requested)
        }
        None => {
            let planner = u32::try_from(planner_tokens).unwrap_or(u32::MAX);
            let ceiling = aggregate.saturating_sub(planner);
            let derived = ceiling / nodes;
            if derived == 0 {
                return Err(TokenPolicyError::NodeLimitExceedsAggregate {
                    requested: 0,
                    planner: planner_tokens,
                    nodes,
                    aggregate,
                });
            }
            Ok(derived)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_expose_the_documented_limits() {
        assert_eq!(
            GenerationProfile::Standard16k.max_output_tokens(),
            Some(16_384)
        );
        assert_eq!(
            GenerationProfile::Standard32k.max_output_tokens(),
            Some(32_768)
        );
        assert_eq!(
            GenerationProfile::Extended64k.max_output_tokens(),
            Some(65_536)
        );
        assert_eq!(
            GenerationProfile::Stress128k.max_output_tokens(),
            Some(131_072)
        );
        assert_eq!(GenerationProfile::ModelMax.max_output_tokens(), None);
        assert_eq!(
            GenerationProfile::from_name("standard-32k"),
            Some(GenerationProfile::Standard32k)
        );
        assert_eq!(GenerationProfile::from_name("nope"), None);
    }

    #[test]
    fn effective_limit_is_the_minimum_of_every_bound() {
        let input = EffectiveLimitInput {
            requested: 32_768,
            endpoint_max: Some(16_384),
            context_window: Some(200_000),
            input_tokens: 1_000,
            protocol_reserve: 500,
            aggregate_remaining: Some(8_000),
            budget_remaining_tokens: None,
        };
        assert_eq!(effective_output_limit(&input).unwrap(), 8_000);
    }

    #[test]
    fn effective_limit_respects_context_minus_input_and_reserve() {
        let input = EffectiveLimitInput {
            requested: 32_768,
            endpoint_max: None,
            context_window: Some(10_000),
            input_tokens: 9_000,
            protocol_reserve: 500,
            aggregate_remaining: None,
            budget_remaining_tokens: None,
        };
        assert_eq!(effective_output_limit(&input).unwrap(), 500);
    }

    #[test]
    fn effective_limit_rejects_instead_of_returning_zero() {
        let input = EffectiveLimitInput {
            requested: 1_024,
            endpoint_max: None,
            context_window: Some(1_000),
            input_tokens: 900,
            protocol_reserve: 200,
            aggregate_remaining: None,
            budget_remaining_tokens: None,
        };
        assert!(matches!(
            effective_output_limit(&input),
            Err(TokenPolicyError::NoEffectiveLimit { .. })
        ));
    }

    #[test]
    fn explicit_node_limit_wins_and_is_validated_against_the_aggregate() {
        // 512 por nó com 3 nós e 20 tokens de planner cabe em 1600.
        assert_eq!(resolve_node_limit(Some(512), 1_600, 20, 3).unwrap(), 512);
        // 526 também cabe — era o valor derivado antes da política explícita.
        assert_eq!(resolve_node_limit(Some(526), 1_600, 20, 3).unwrap(), 526);
    }

    #[test]
    fn explicit_node_limit_above_the_aggregate_is_rejected_not_clamped() {
        let err = resolve_node_limit(Some(32_768), 1_600, 20, 3).unwrap_err();
        assert!(matches!(
            err,
            TokenPolicyError::NodeLimitExceedsAggregate {
                requested: 32_768,
                ..
            }
        ));
    }

    #[test]
    fn legacy_derivation_is_preserved_when_no_explicit_limit_exists() {
        assert_eq!(resolve_node_limit(None, 1_600, 20, 3).unwrap(), 526);
    }

    #[test]
    fn zero_explicit_limit_is_rejected() {
        assert!(matches!(
            resolve_node_limit(Some(0), 1_600, 20, 3),
            Err(TokenPolicyError::NoEffectiveLimit { .. })
        ));
    }
}
