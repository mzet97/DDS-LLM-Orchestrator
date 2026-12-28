//! Perfis QoS por tópico — espelham o `dds_backend` Python (medidos via SEDP
//! em 2026-07-17, ver specs/010-interop-spike/REPORT.md §3).
//!
//! SEM paridade aqui o matching XTypes com a malha Python não acontece:
//! - `Tasks`/`TaskOutput` exigem `Ownership=Exclusive` (strength por papel);
//! - a definição de tópico (ktopic) compara reliability/liveliness/deadline —
//!   devem ser idênticos aos do peer;
//! - `AgentRegistry` é Shared + Liveliness ManualByTopic (heartbeat).

#[cfg(feature = "dds")]
pub mod profiles {
    use cyclonedds::{
        DdsResult, Durability, History, Liveliness, Ownership, Qos, QosBuilder, Reliability,
    };

    const TEN_S: i64 = 10_000_000_000;
    const FIVE_S: i64 = 5_000_000_000;
    const THIRTY_S: i64 = 30_000_000_000;
    const LATENCY_50MS: i64 = 50_000_000;
    const LLM_HISTORY_DEPTH: i32 = 10;
    /// Profundidade de rajada para `LLM.CloudRequest` e `LLM.CloudError`
    /// (T08 / EXP10 — concorrência até 256 sem descarte silencioso no RHC/WHC;
    /// Volatile evita replay de pedidos antigos após reinício do gateway).
    const LLM_CLOUD_REQUEST_HISTORY_DEPTH: i32 = 256;
    /// Profundidade do histórico GLOBAL keyless de `LLM.InferenceResult`
    /// (Gate C2, dimensionado pelo microteste da Fase 3 — ver doc de
    /// [`profiles::llm_result`]).
    const LLM_RESULT_HISTORY_DEPTH: i32 = 256;

    /// Override experimental granular de políticas QoS (EXP5 Etapa 1/2),
    /// ativado exclusivamente quando `TESE_QOS_OVERRIDE_JSON` está definida.
    /// Quando ausente, custo zero em produção (`OnceLock` retorna `None`).
    #[derive(Debug, Clone, serde::Deserialize, Default)]
    pub struct ExperimentQosOverride {
        pub topic: Option<String>,
        pub profile: Option<String>,
        pub reliability: Option<String>,
        pub durability: Option<String>,
        pub history_depth: Option<i32>,
        pub liveliness_lease_ms: Option<u64>,
        pub deadline_ms: Option<u64>,
        pub transport_priority: Option<i32>,
    }

    fn experiment_qos_override() -> Option<&'static ExperimentQosOverride> {
        static OVERRIDE: std::sync::OnceLock<Option<ExperimentQosOverride>> =
            std::sync::OnceLock::new();
        OVERRIDE
            .get_or_init(|| {
                let raw = std::env::var("TESE_QOS_OVERRIDE_JSON").ok()?;
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return None;
                }
                match serde_json::from_str::<ExperimentQosOverride>(trimmed) {
                    Ok(cfg) => Some(cfg),
                    Err(e) => {
                        tracing::warn!(error = %e, "TESE_QOS_OVERRIDE_JSON invalido; ignorado");
                        None
                    }
                }
            })
            .as_ref()
    }

    /// Aplica um [`ExperimentQosOverride`] sobre um `QosBuilder` já inicializado.
    pub fn apply_override_to_builder(
        mut b: QosBuilder,
        ov: &ExperimentQosOverride,
    ) -> DdsResult<QosBuilder> {
        if let Some(profile_name) = ov.profile.as_deref() {
            let (structural, knobs) = dds_contract::qos::qos_profile(profile_name)
                .map_err(|_| cyclonedds::DdsError::from(-1i32))?;
            b = structural.apply_to(b);
            b = b.transport_priority(knobs.transport_priority);
        }
        if let Some(rel) = ov.reliability.as_deref() {
            match rel.to_ascii_lowercase().as_str() {
                "best_effort" | "besteffort" => b = b.best_effort(),
                "reliable" => b = b.reliability(Reliability::Reliable, TEN_S),
                _ => {}
            }
        }
        if let Some(dur) = ov.durability.as_deref() {
            match dur.to_ascii_lowercase().as_str() {
                "volatile" => b = b.durability(Durability::Volatile),
                "transient_local" | "transientlocal" => {
                    b = b.durability(Durability::TransientLocal)
                }
                _ => {}
            }
        }
        if let Some(depth) = ov.history_depth.filter(|&d| d > 0) {
            b = b.history(History::KeepLast(depth));
        }
        if let Some(lease_ms) = ov.liveliness_lease_ms.filter(|&ms| ms > 0) {
            let ns = i64::try_from(lease_ms.saturating_mul(1_000_000)).unwrap_or(TEN_S);
            b = b.liveliness(Liveliness::Automatic, ns);
        }
        if let Some(dl_ms) = ov.deadline_ms.filter(|&ms| ms > 0) {
            let ns = i64::try_from(dl_ms.saturating_mul(1_000_000)).unwrap_or(TEN_S);
            b = b.deadline(ns);
        }
        if let Some(tprio) = ov.transport_priority {
            b = b.transport_priority(tprio);
        }
        Ok(b)
    }

    fn maybe_apply_override(b: QosBuilder, topic_kind: &str) -> DdsResult<QosBuilder> {
        let Some(ov) = experiment_qos_override() else {
            return Ok(b);
        };
        let applies = match ov.topic.as_deref() {
            None | Some("all") | Some("both") => true,
            Some(t) => t.eq_ignore_ascii_case(topic_kind),
        };
        if applies {
            apply_override_to_builder(b, ov)
        } else {
            Ok(b)
        }
    }

    /// `Tasks`: Reliable(10s), TransientLocal, KeepLast(50), Exclusive,
    /// liveliness automático lease 10 s, latency 50 ms, tprio 8.
    /// `strength`: papel do writer (cliente=10, agente=100, orq=200); readers: `None`.
    pub fn tasks(strength: Option<i32>) -> DdsResult<Qos> {
        let mut b = QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(50))
            .ownership(Ownership::Exclusive)
            .liveliness(Liveliness::Automatic, TEN_S)
            .latency_budget(LATENCY_50MS)
            .transport_priority(8);
        b = maybe_apply_override(b, "tasks")?;
        if let Some(s) = strength {
            b = b.ownership_strength(s);
        }
        b.build()
    }

    /// Reader dedicado de arbitragem de ownership (`read_task_mesh` -> `last_of`):
    /// mesmas políticas RxO de `tasks(None)`, mas `History::KeepLast(1)` (History
    /// não é RxO em DDS), evitando reter até 50 amostras CDR por instância no RHC.
    pub fn tasks_mesh_reader() -> DdsResult<Qos> {
        let mut b = QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1))
            .ownership(Ownership::Exclusive)
            .liveliness(Liveliness::Automatic, TEN_S)
            .latency_budget(LATENCY_50MS)
            .transport_priority(8);
        b = maybe_apply_override(b, "tasks")?;
        b.build()
    }

    /// `Tasks` para DataWriters (`tasks_writers` e `tasks_writer_client` — Fase 919 A2 M8):
    /// mesmas políticas RxO de `tasks(strength)`, mas `History::KeepAll` com
    /// `DurabilityService(KeepLast(1))`.
    ///
    /// Motivo (provado via dump ao vivo + fonte CycloneDDS `ddsi_endpoint.c:941` e
    /// `ddsi_hbcontrol.c:231`): em writers `KEEP_LAST`, o CycloneDDS fixa
    /// `whc_low = whc_high = INT32_MAX` (2 GiB), suprimindo pedidos de `ACKNACK`
    /// (`HEARTBEAT FINAL=0`) sempre que o intervalo entre escritas fica abaixo de
    /// 80 ms (>12,5 msg/s). Isso retém 100% dos buffers CDR (4 KiB) e nós WHC sem
    /// ack (~280 MiB/min) até o tráfego pausar >=100 ms. Com `KeepAll` +
    /// `DurabilityService(KeepLast(1))`, o CycloneDDS ativa `whc_low=100 KiB` /
    /// `whc_high=500 KiB` (drenando a WHC a cada ~70 ms) mantendo `tldepth=1` e
    /// 100% de compatibilidade RxO com readers `KeepLast` existentes.
    pub fn tasks_writer(strength: Option<i32>) -> DdsResult<Qos> {
        let mut b = QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepAll)
            .durability_service(History::KeepLast(1), -1, -1, -1)
            .ownership(Ownership::Exclusive)
            .liveliness(Liveliness::Automatic, TEN_S)
            .latency_budget(LATENCY_50MS)
            .transport_priority(8);
        b = maybe_apply_override(b, "tasks")?;
        if let Some(s) = strength {
            b = b.ownership_strength(s);
        }
        b.build()
    }

    /// `Tasks` com QoS configurável por perfil (para campanha experimental).
    /// Aplica políticas estruturais do perfil + strength do papel.
    ///
    /// **Knobs online DESCARTADOS deliberadamente (T-820-20/P3 — documentado):**
    /// o `OnlineKnobs` devolvido por `qos_profile()` é ignorado e o
    /// TransportPriority (8) e o LatencyBudget (50 ms) são FORÇADOS aqui — os
    /// mesmos valores do perfil de produção `tasks()`. O perfil só muda as
    /// políticas estruturais (Reliability/Durability/History/Ownership/
    /// Liveliness/Deadline), que é o que afeta matching e retenção; os knobs
    /// quentes do decisor continuam tendo efeito apenas via
    /// `tasks_with_knobs`/`apply_tasks_knobs`.
    pub fn tasks_with_profile(profile_name: &str, strength: Option<i32>) -> DdsResult<Qos> {
        use dds_contract::qos::qos_profile;

        let (structural, _knobs) =
            qos_profile(profile_name).map_err(|_| cyclonedds::DdsError::from(-1i32))?;

        let mut builder = cyclonedds::QosBuilder::new();
        builder = structural.apply_to(builder);
        builder = builder.latency_budget(LATENCY_50MS).transport_priority(8);
        if let Some(s) = strength {
            builder = builder.ownership_strength(s);
        }
        builder.build()
    }

    /// `TaskOutput`: Reliable(10s), TransientLocal, KeepLast(64), Exclusive,
    /// deadline ∞ (chunks `(task_id, seq_num)` são imutáveis/write-once),
    /// liveliness automático lease ∞, latency 50 ms, tprio 8.
    ///
    /// Fase 919 A2 (M10): omitir `deadline(10s)` neste tópico imutável evita um
    /// bug no CycloneDDS (`dds_rhc_default.c:546` em `dds_rhc_default_deadline_missed_cb`),
    /// que zera `inst->wr_iid_islive = 0` ao vencer o deadline sem migrar `wr_iid`
    /// para `rhc->registrations`. Quando o mesmo writer faz `unregister_instance`
    /// após 10 s (janela de dreno de 12 s ou stream > 10 s), `dds_rhc_register`
    /// incrementa `wrcount` de `1 -> 2` e o unregister subsequente só reduz `2 -> 1`,
    /// retendo `rhc_instance` + `ddsi_tkmap` permanentemente no assinante.
    pub fn task_output(strength: Option<i32>) -> DdsResult<Qos> {
        let mut b = QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(64))
            .ownership(Ownership::Exclusive)
            .latency_budget(LATENCY_50MS)
            .transport_priority(8);
        b = maybe_apply_override(b, "task_output")?;
        if let Some(s) = strength {
            b = b.ownership_strength(s);
        }
        b.build()
    }

    /// `TaskOutput` para DataWriter (`outputs_writer` — Fase 919 A2 M8/M10):
    /// mesmas políticas RxO de `task_output(strength)` (sem deadline periódico),
    /// com `History::KeepAll` + `DurabilityService(KeepLast(1))` para ativar
    /// `whc_low/whc_high` finitos e drenagem contínua de `ACKNACK` na WHC.
    pub fn task_output_writer(strength: Option<i32>) -> DdsResult<Qos> {
        let mut b = QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepAll)
            .durability_service(History::KeepLast(1), -1, -1, -1)
            .ownership(Ownership::Exclusive)
            .latency_budget(LATENCY_50MS)
            .transport_priority(8);
        b = maybe_apply_override(b, "task_output")?;
        if let Some(s) = strength {
            b = b.ownership_strength(s);
        }
        b.build()
    }

    /// `AgentRegistry`: Reliable(10s), TransientLocal, KeepLast(1), **Shared**,
    /// deadline 30 s, Liveliness ManualByTopic lease 10 s, latency 50 ms, tprio 8.
    pub fn agent_registry() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1))
            .ownership(Ownership::Shared)
            .deadline(THIRTY_S)
            .liveliness(Liveliness::ManualByTopic, TEN_S)
            .latency_budget(LATENCY_50MS)
            .transport_priority(8)
            .build()
    }

    /// `SystemMetrics`: BestEffort, Volatile, KeepLast(1), Shared.
    pub fn system_metrics() -> DdsResult<Qos> {
        QosBuilder::new()
            .best_effort()
            .durability(Durability::Volatile)
            .history(History::KeepLast(1))
            .build()
    }

    /// `ServerStatus`: BestEffort, Volatile, KeepLast(1), Shared.
    /// Matches the keyless heartbeat semantics of the C++ llama-server.
    pub fn server_status() -> DdsResult<Qos> {
        QosBuilder::new()
            .best_effort()
            .durability(Durability::Volatile)
            .history(History::KeepLast(1))
            .build()
    }

    /// `QoS.Metric`: Reliable(5s), TransientLocal, KeepLast(100), tprio 7.
    /// Espelha `qos_qos_metric()` do `dds_data_space.py`.
    pub fn qos_metric() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, FIVE_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(100))
            .transport_priority(7)
            .build()
    }

    /// `QoS.Violation`: Reliable(5s), TransientLocal, KeepLast(1000), tprio 8.
    /// Espelha `qos_qos_violation()` do `dds_data_space.py`.
    pub fn qos_violation() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, FIVE_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1000))
            .transport_priority(8)
            .build()
    }

    /// `QoS.Discovery`: Reliable(5s), Volatile, KeepLast(50), tprio 6.
    /// Espelha `qos_discovery_event()` do `dds_data_space.py`.
    pub fn qos_discovery() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, FIVE_S)
            .durability(Durability::Volatile)
            .history(History::KeepLast(50))
            .transport_priority(6)
            .build()
    }

    /// `Execution.Trace`: Reliable(10s), TransientLocal, KeepLast(256),
    /// Exclusive, tprio 5. Espelha `qos_execution_trace()` do `dds_data_space.py`.
    pub fn execution_trace() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(256))
            .ownership(Ownership::Exclusive)
            .transport_priority(5)
            .build()
    }

    /// `Tasks` com knobs online do decisor (REQ-405): mesma estrutura de
    /// `tasks()`, mas sobrescreve TransportPriority/OwnershipStrength.
    ///
    /// NOTA (limitação medida, 2026-07-18): `latency_budget` NÃO é mutável em
    /// runtime neste CycloneDDS — `dds_set_qos` com delta em LatencyBudget
    /// retorna `OUT_OF_MEMORY` (repro em `spike-interop::diag-knobs`). Por isso
    /// o campo é omitido aqui (herda o valor corrente do writer); apenas
    /// TransportPriority e OwnershipStrength são aplicados quentes.
    pub fn tasks_with_knobs(
        strength: Option<i32>,
        knobs: &dds_contract::qos::OnlineKnobs,
    ) -> DdsResult<Qos> {
        let s = knobs.ownership_strength;
        let effective = strength.or(Some(s));
        let mut b = QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepAll)
            .durability_service(History::KeepLast(1), -1, -1, -1)
            .ownership(Ownership::Exclusive)
            .liveliness(Liveliness::Automatic, TEN_S)
            .transport_priority(knobs.transport_priority);
        b = maybe_apply_override(b, "tasks")?;
        if let Some(sv) = effective {
            b = b.ownership_strength(sv);
        }
        b.build()
    }

    /// Tópicos `LLM.*` (orchestrator::, keyless): Reliable(10s), TransientLocal,
    /// KeepLast(10), Shared e ResourceLimits(10, 1, 10).
    /// Usado para `LLM.InferenceRequest` e `LLM.InferenceError` legados.
    /// Para `LLM.CloudRequest`/`LLM.CloudError` ver [`cloud_request`].
    pub fn llm() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(LLM_HISTORY_DEPTH))
            .resource_limits(LLM_HISTORY_DEPTH, 1, LLM_HISTORY_DEPTH)
            .build()
    }

    /// Tópicos `LLM.CloudRequest` e `LLM.CloudError` (CloudInferenceV2, keyless):
    /// Reliable(10s), **Volatile**, KeepLast(256), Shared e
    /// ResourceLimits(256, 1, 256) (T08 / Bloco 0).
    ///
    /// Substitui `profiles::llm()` (KeepLast 10 + TransientLocal) no caminho
    /// cloud: elimina descartes silenciosos sob rajada concorrente até 256
    /// (EXP10) e impede replay indevido de chamadas pagas quando um gateway
    /// reinicia (Volatile).
    pub fn cloud_request() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::Volatile)
            .history(History::KeepLast(LLM_CLOUD_REQUEST_HISTORY_DEPTH))
            .resource_limits(
                LLM_CLOUD_REQUEST_HISTORY_DEPTH,
                1,
                LLM_CLOUD_REQUEST_HISTORY_DEPTH,
            )
            .build()
    }

    /// Tópico `LLM.InferenceResult` (keyless, streaming): Reliable(10s),
    /// TransientLocal, KeepLast(256), Shared, ResourceLimits(256, 1, 256),
    /// DurabilityService(KeepLast 256, 256/1/256).
    ///
    /// Perfil separado de Request/Error desde a Fase 3 (DDS-QOS-004, Gate C2):
    /// o histórico é GLOBAL (instância keyless única) e compartilhado por
    /// todos os chunks de todos os streams concorrentes. O microteste
    /// `tests/llm_result_backlog.rs` mediu, com KeepLast(10), perda de
    /// 108/128 amostras num stream único com reader rápido (overwrite no RHC
    /// do reader antes do take drenar). 256 cobre a matriz mínima do plano
    /// (4 streams × 64 chunks) com folga; o número final é revisado com os
    /// dados da campanha da Fase 11. WHC/memória: ~256 amostras × ~1 KB por
    /// entidade — desprezível frente ao risco de perda.
    ///
    /// O `durability_service` é obrigatório para late joiners: no CycloneDDS,
    /// a retenção TransientLocal para entrega histórica usa a política
    /// DurabilityService — default KeepLast(1), que entregava apenas a
    /// amostra mais recente (medido: 1/64 no cenário D2/D3 do microteste).
    pub fn llm_result() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(LLM_RESULT_HISTORY_DEPTH))
            .resource_limits(LLM_RESULT_HISTORY_DEPTH, 1, LLM_RESULT_HISTORY_DEPTH)
            .durability_service(
                History::KeepLast(LLM_RESULT_HISTORY_DEPTH),
                LLM_RESULT_HISTORY_DEPTH,
                1,
                LLM_RESULT_HISTORY_DEPTH,
            )
            .build()
    }

    /// `Context.Snapshot`: Reliable(10s), TransientLocal, KeepLast(1), Exclusive.
    pub fn context_snapshot() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1))
            .ownership(Ownership::Exclusive)
            .build()
    }

    /// `Context.Update`: Reliable(10s), TransientLocal, KeepLast(10), Exclusive.
    ///
    /// T-850-03/D2: Durability alinhada ao Python (`qos_context_update()` —
    /// Reliable+**TransientLocal**+KeepLast(10)+Exclusive). O Rust usava
    /// Volatile: Durability é Requested-Offered — um writer Volatile NÃO
    /// satisfaz readers TransientLocal (quebra o context-store late-joiner,
    /// que precisa receber a última atualização após (re)conectar), enquanto
    /// um writer TransientLocal serve tanto readers TL quanto Volatile.
    /// KeepLast(10) retém as 10 atualizações mais recentes por instância.
    pub fn context_update() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(10))
            .ownership(Ownership::Exclusive)
            .build()
    }

    /// `ToolCall.Request`: Reliable(10s), TransientLocal, KeepLast(10),
    /// Exclusive.
    ///
    /// T-850-03/D3: histórico alinhado ao Python (`qos_tool_call()` —
    /// KeepLast(10)); o Rust usava KeepLast(5), o que reduzia o backlog
    /// disponível para consumidores tardios do gateway MCP (a instância é
    /// atualizada in-place pelo contrato — sem tópico de resposta — e um
    /// consumer lento depende do histórico retido).
    pub fn tool_call() -> DdsResult<Qos> {
        tool_call_with_strength(None)
    }

    /// Reader dedicado de leitura pontual (`read_tool_call_mesh` -> `last_of`):
    /// mesmas políticas RxO de `tool_call()`, com `History::KeepLast(1)`.
    pub fn tool_call_mesh_reader() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1))
            .ownership(Ownership::Exclusive)
            .build()
    }

    /// `ToolCall.Request` com strength por papel (T-890-06, espelho do
    /// protocolo de Tasks): quem PUBLICA o pedido escreve sem querer ser
    /// dono (`Some(STRENGTH_CLIENT)`), e o GATEWAY reivindica/evoluí a
    /// MESMA instância com força de agente (`Some(STRENGTH_AGENT)`) — com
    /// `Ownership=Exclusive`, escritas de strength menor/igual de outro
    /// writer são rejeitadas pelo RHC enquanto o primeiro writer vive
    /// (mesma semântica do P0-1 do T-820 nas Tasks).
    pub fn tool_call_with_strength(strength: Option<i32>) -> DdsResult<Qos> {
        let mut b = QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(10))
            .ownership(Ownership::Exclusive);
        if let Some(s) = strength {
            b = b.ownership_strength(s);
        }
        b.build()
    }

    /// `Security.PolicySnapshot`/`Security.PolicyUpdate`: no Python ambos usam
    /// `qos_security_policy()` — Reliable(5s), TransientLocal, KeepLast(1),
    /// Exclusive, tprio 9. Mantidas duas funções pelos nomes semânticos.
    pub fn security_snapshot() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, FIVE_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1))
            .ownership(Ownership::Exclusive)
            .transport_priority(9)
            .build()
    }

    /// `Security.PolicyUpdate`: mesmo perfil do Python (`qos_security_policy`).
    pub fn security_update() -> DdsResult<Qos> {
        security_snapshot()
    }

    /// `QoS.RoutingProfile`: Reliable(5s), TransientLocal, KeepLast(1), tprio 9.
    /// Espelha `qos_qos_routing_profile()` do `dds_data_space.py` (sem Ownership
    /// explícito → Shared, default).
    pub fn qos_routing() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, FIVE_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1))
            .transport_priority(9)
            .build()
    }

    /// Perfis da fase 900 (T-900-M1-03) — WorkflowPlanning.idl, contracts.md
    /// §"QoS por entidade": TODOS Reliable(1s), TransientLocal, KeepLast(1),
    /// Shared, ResourceLimits(N, N, 1). `Agent.Capabilities` acrescenta
    /// Deadline 10s + Liveliness ManualByTopic lease 10s (heartbeat 5s,
    /// expires <= 10s). Limites são proposta de engenharia (R-BOUNDS),
    /// não medição.
    pub mod workflow {
        use cyclonedds::{
            DdsResult, Durability, History, Liveliness, Qos, QosBuilder, Reliability,
        };

        const ONE_S: i64 = 1_000_000_000;
        const TEN_S: i64 = 10_000_000_000;

        fn base(max_instances: i32) -> DdsResult<Qos> {
            QosBuilder::new()
                .reliability(Reliability::Reliable, ONE_S)
                .durability(Durability::TransientLocal)
                .history(History::KeepLast(1))
                .resource_limits(max_instances, max_instances, 1)
                .build()
        }

        /// `Workflow.Intent` — 64 instâncias pendentes.
        pub fn intent() -> DdsResult<Qos> {
            base(64)
        }

        /// `Routing.Decision` — 256 instâncias.
        pub fn decision() -> DdsResult<Qos> {
            base(256)
        }

        /// `Agent.Capabilities` — 256 instâncias + Deadline 10s +
        /// Liveliness ManualByTopic lease 10s.
        pub fn capabilities() -> DdsResult<Qos> {
            QosBuilder::new()
                .reliability(Reliability::Reliable, ONE_S)
                .durability(Durability::TransientLocal)
                .history(History::KeepLast(1))
                .resource_limits(256, 256, 1)
                .deadline(TEN_S)
                .liveliness(Liveliness::ManualByTopic, TEN_S)
                .build()
        }

        /// `Workflow.Plan` — 32 workflows ativos.
        pub fn plan() -> DdsResult<Qos> {
            base(32)
        }

        /// `Workflow.State` — 32 workflows ativos.
        pub fn state() -> DdsResult<Qos> {
            base(32)
        }
    }

    /// `Studio.NodePresence` (T-890, 19º tópico): perfil aprovado igual ao de
    /// `AgentRegistry` — Reliable(10s), TransientLocal, KeepLast(1), Shared,
    /// deadline 30 s, Liveliness **ManualByTopic** lease 10 s, latency 50 ms,
    /// tprio 8.
    ///
    /// Presença de instalações do Studio (descoberta DDS-nativa — mDNS
    /// eliminado): TransientLocal+KeepLast(1) entrega a ÚLTIMA presença a um
    /// Studio/GUI que chega tarde; o heartbeat do publicador é de 5 s
    /// (aplicação) contra lease 10 s ManualByTopic — uma instalação morta
    /// sem `dispose` some da malha em ≤ 10 s (mesma mecânica de morte de
    /// agente em `AgentRegistry`).
    pub fn studio_node_presence() -> DdsResult<Qos> {
        QosBuilder::new()
            .reliability(Reliability::Reliable, TEN_S)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(1))
            .deadline(THIRTY_S)
            .liveliness(Liveliness::ManualByTopic, TEN_S)
            .latency_budget(LATENCY_50MS)
            .transport_priority(8)
            .build()
    }
}

#[cfg(all(test, feature = "dds"))]
mod tests {
    use super::profiles;
    use cyclonedds::{Durability, History, Reliability};

    #[test]
    fn llm_profile_bounds_the_single_keyless_instance() {
        let qos = profiles::llm().expect("LLM QoS should build");

        assert_eq!(
            qos.reliability().expect("reliability").expect("configured"),
            (Reliability::Reliable, 10_000_000_000)
        );
        assert_eq!(
            qos.durability().expect("durability").expect("configured"),
            Durability::TransientLocal
        );
        assert_eq!(
            qos.history().expect("history").expect("configured"),
            History::KeepLast(10)
        );
        let limits = qos
            .resource_limits()
            .expect("resource limits")
            .expect("configured");
        assert_eq!(limits.max_samples, 10);
        assert_eq!(limits.max_instances, 1);
        assert_eq!(limits.max_samples_per_instance, 10);
    }

    #[test]
    fn llm_result_profile_is_dimensioned_for_streaming() {
        // DDS-QOS-004 / Gate C2: Result tem perfil próprio, mais profundo que
        // Request/Error (KeepLast(10) global causava perda medida de 108/128
        // num stream de 128 chunks — ver tests/llm_result_backlog.rs).
        let result = profiles::llm_result().expect("LLM Result QoS should build");
        let request = profiles::llm().expect("LLM Request QoS should build");

        assert_eq!(
            result
                .durability()
                .expect("durability")
                .expect("configured"),
            cyclonedds::Durability::TransientLocal
        );
        assert_eq!(
            result
                .reliability()
                .expect("reliability")
                .expect("configured"),
            (Reliability::Reliable, 10_000_000_000)
        );
        let result_depth = match result.history().expect("history").expect("configured") {
            History::KeepLast(d) => d,
            other => panic!("Result deve ser KeepLast, não {other:?}"),
        };
        let request_depth = match request.history().expect("history").expect("configured") {
            History::KeepLast(d) => d,
            other => panic!("Request deve ser KeepLast, não {other:?}"),
        };
        assert!(
            result_depth >= 8 * request_depth,
            "Result ({result_depth}) deve ser muito mais profundo que Request ({request_depth})"
        );
        let limits = result
            .resource_limits()
            .expect("resource limits")
            .expect("configured");
        assert_eq!(limits.max_samples, result_depth);
        assert_eq!(limits.max_samples_per_instance, result_depth);
    }

    // T-850-03/D2: `Context.Update` no Rust usava Volatile enquanto o Python
    // usava TransientLocal. Durability é RxO — writer Volatile não satisfaz
    // readers TransientLocal (context-store late-joiner ficaria sem a última
    // atualização); writer TL serve ambos. O Rust é que cedia, nunca o Python.
    #[test]
    fn context_update_is_transient_local_for_late_joiners() {
        let qos = profiles::context_update().expect("Context.Update QoS should build");

        assert_eq!(
            qos.durability().expect("durability").expect("configured"),
            Durability::TransientLocal
        );
        assert_eq!(
            qos.history().expect("history").expect("configured"),
            History::KeepLast(10)
        );
        assert_eq!(
            qos.reliability().expect("reliability").expect("configured"),
            (Reliability::Reliable, 10_000_000_000)
        );
    }

    // T-850-03/D3: `ToolCall.Request` no Rust usava KeepLast(5) contra
    // KeepLast(10) no Python — backlog maior para consumidores tardios.
    #[test]
    fn tool_call_matches_python_history_depth() {
        let qos = profiles::tool_call().expect("ToolCall.Request QoS should build");

        assert_eq!(
            qos.history().expect("history").expect("configured"),
            History::KeepLast(10)
        );
        assert_eq!(
            qos.durability().expect("durability").expect("configured"),
            Durability::TransientLocal
        );
    }

    // T-890: `Studio.NodePresence` usa o perfil aprovado, igual ao de
    // `AgentRegistry` (Reliable+TransientLocal+KeepLast(1)+ManualByTopic) —
    // late joiner recebe a última presença; morte silenciosa some em ≤ 10 s.
    #[test]
    fn studio_node_presence_is_agent_registry_like() {
        use cyclonedds::Liveliness;

        let studio = profiles::studio_node_presence().expect("Studio QoS should build");
        let agents = profiles::agent_registry().expect("Agent QoS should build");

        assert_eq!(
            studio.reliability().expect("reliability").expect("cfg"),
            (Reliability::Reliable, 10_000_000_000)
        );
        assert_eq!(
            studio.durability().expect("durability").expect("cfg"),
            Durability::TransientLocal
        );
        assert_eq!(
            studio.history().expect("history").expect("cfg"),
            History::KeepLast(1)
        );
        assert_eq!(
            studio.liveliness().expect("liveliness").expect("cfg"),
            (Liveliness::ManualByTopic, 10_000_000_000)
        );
        // Structural equality com AgentRegistry: mesmas políticas nos mesmos
        // campos (o perfil aprovado é o do registro de agentes).
        assert_eq!(
            studio.deadline().expect("deadline").expect("cfg"),
            agents.deadline().expect("deadline").expect("cfg")
        );
    }

    #[test]
    fn cloud_request_profile_is_volatile_with_burst_depth_256() {
        let qos = profiles::cloud_request().expect("cloud_request QoS should build");
        assert_eq!(
            qos.reliability().expect("reliability").expect("configured"),
            (Reliability::Reliable, 10_000_000_000)
        );
        assert_eq!(
            qos.durability().expect("durability").expect("configured"),
            Durability::Volatile
        );
        assert_eq!(
            qos.history().expect("history").expect("configured"),
            History::KeepLast(256)
        );
        let limits = qos
            .resource_limits()
            .expect("resource limits")
            .expect("configured");
        assert_eq!(limits.max_samples, 256);
        assert_eq!(limits.max_instances, 1);
        assert_eq!(limits.max_samples_per_instance, 256);
    }

    #[test]
    fn experiment_qos_override_applies_single_policy_changes() {
        let base = cyclonedds::QosBuilder::new()
            .reliability(Reliability::Reliable, 10_000_000_000)
            .durability(Durability::TransientLocal)
            .history(History::KeepLast(50));
        let ov = profiles::ExperimentQosOverride {
            reliability: Some("best_effort".into()),
            durability: Some("volatile".into()),
            history_depth: Some(32),
            deadline_ms: Some(2000),
            transport_priority: Some(2),
            ..Default::default()
        };
        let built = profiles::apply_override_to_builder(base, &ov)
            .expect("apply override")
            .build()
            .expect("build overridden QoS");
        assert_eq!(
            built.reliability().unwrap().unwrap().0,
            Reliability::BestEffort
        );
        assert_eq!(built.durability().unwrap().unwrap(), Durability::Volatile);
        assert_eq!(built.history().unwrap().unwrap(), History::KeepLast(32));
        assert_eq!(built.deadline().unwrap().unwrap(), 2_000_000_000);
        assert_eq!(built.transport_priority().unwrap().unwrap(), 2);
    }

    #[test]
    fn task_output_profiles_omit_periodic_deadline_for_immutable_chunks() {
        let r = profiles::task_output(None).expect("task_output QoS");
        let w = profiles::task_output_writer(Some(100)).expect("task_output_writer QoS");
        // Sem deadline periódico finito (evita bug dds_rhc_default.c:546 no CycloneDDS).
        assert!(
            matches!(
                r.deadline().expect("reader deadline"),
                None | Some(i64::MAX)
            ),
            "task_output reader não deve impor deadline periódico finito"
        );
        assert!(
            matches!(
                w.deadline().expect("writer deadline"),
                None | Some(i64::MAX)
            ),
            "task_output writer não deve impor deadline periódico finito"
        );
    }
}
