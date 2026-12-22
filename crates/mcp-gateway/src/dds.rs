//! Construção do serviço sobre o DataSpace real (CycloneDDS) — feature `dds`.
//!
//! ## Nota sobre o tópico `ToolCall.Request` (desvio documentado da spec)
//!
//! `DataSpace::new(domain, strength)` já cria participant + 19 tópicos canônicos (Studio.NodePresence incluso — T-890)
//! canônicos, INCLUINDO `ToolCall.Request` com `qos::profiles::tool_call()`
//! (Reliable 10s, TransientLocal, KeepLast 5, **Exclusive**) — perfil medido
//! na malha Python via SEDP (2026-07-17). Por isso este módulo NÃO cria um
//! segundo `Topic::<ToolCallRequest>` com `qos::profiles::llm()`:
//!
//! - um 2º `Topic` de mesmo nome e QoS diferente no MESMO participant é
//!   inconsistente para o CycloneDDS (falha na criação);
//! - `llm()` não seta ownership (default Shared) — e Shared não casa com os
//!   endpoints **Exclusive** da malha Python (ownership kind precisa ser igual
//!   no match reader/writer). Usar `llm()` quebraria a interop.
//!
//! O serviço usa `write_tool_call`/`subscribe_tool_calls` do próprio DataSpace.
//!
//! ## Strength do writer
//!
//! O gateway sobe com `STRENGTH_ORCHESTRATOR` (200): como o tópico é Exclusive
//! Ownership, o writer que grava o RESULTADO na instância criada pelo
//! requester precisa ter strength >= a dele (agente=100, cliente=10) — senão
//! as atualizações de status seriam filtradas pela arbitragem.

use crate::claim::{FileClaimStore, OwnerId};
use crate::handler::ToolRegistry;
use crate::mcp::{connect_registry, McpServerConfig};
use crate::service::ToolCallService;
use crate::tools::{external_tools, FilesystemTool};
use anyhow::{Context, Result};
use dds_dataspace::DataSpace;
use std::path::Path;
use std::sync::Arc;

/// Registry padrão do gateway: `filesystem.*` (raiz sandbox) + os 14 stubs
/// externos documentados (`github.*`, `web.*`, `database.*`, `cicd.*`).
pub fn default_registry(filesystem_root: impl AsRef<Path>) -> Result<ToolRegistry> {
    let registry = ToolRegistry::new();
    for tool in
        FilesystemTool::ops(filesystem_root).context("falha ao preparar a raiz do sandbox")?
    {
        registry.register(tool);
    }
    for stub in external_tools() {
        registry.register(stub);
    }
    Ok(registry)
}

/// Sobe o gateway completo: DataSpace no domínio (strength de orquestrador) +
/// registry padrão + política distribuída fail-closed. Pronto para `service.run()`.
pub fn build_service(
    domain_id: u32,
    filesystem_root: impl AsRef<Path>,
) -> Result<Arc<ToolCallService<DataSpace>>> {
    let data_space = DataSpace::new(domain_id, DataSpace::STRENGTH_ORCHESTRATOR)
        .context("falha ao subir o DataSpace")?;
    build_service_from_data_space(data_space, filesystem_root)
}

/// Sobe o gateway com um registry **já montado** — usado no modo cliente MCP,
/// em que o registry vem de `tools/list` (e não das tools nativas).
pub fn build_service_with_registry(
    domain_id: u32,
    filesystem_root: impl AsRef<Path>,
    registry: ToolRegistry,
) -> Result<Arc<ToolCallService<DataSpace>>> {
    let data_space = DataSpace::new(domain_id, DataSpace::STRENGTH_ORCHESTRATOR)
        .context("falha ao subir o DataSpace")?;
    build_service_from_parts(data_space, filesystem_root, registry)
}

/// Registry do modo **cliente MCP**: APENAS as tools anunciadas por
/// `tools/list` do servidor MCP (as tools nativas e os stubs externos NÃO
/// são registrados).
pub async fn mcp_registry(config: &McpServerConfig) -> Result<ToolRegistry> {
    let (registry, _client) = connect_registry(config)
        .await
        .map_err(|error| anyhow::anyhow!("falha ao conectar no servidor MCP: {error}"))?;
    Ok(registry)
}

#[cfg(feature = "security")]
pub fn build_service_with_security(
    domain_id: u32,
    filesystem_root: impl AsRef<Path>,
    security: Option<dds_dataspace::SecurityConfig>,
) -> Result<Arc<ToolCallService<DataSpace>>> {
    let data_space = DataSpace::new_with_profile_and_security(
        domain_id,
        DataSpace::STRENGTH_ORCHESTRATOR,
        None,
        security,
    )
    .context("falha ao subir o DataSpace")?;
    build_service_from_data_space(data_space, filesystem_root)
}

/// Sobe o gateway com DDS-Security e um registry já montado (modo cliente MCP).
#[cfg(feature = "security")]
pub fn build_service_with_security_and_registry(
    domain_id: u32,
    filesystem_root: impl AsRef<Path>,
    security: Option<dds_dataspace::SecurityConfig>,
    registry: ToolRegistry,
) -> Result<Arc<ToolCallService<DataSpace>>> {
    let data_space = DataSpace::new_with_profile_and_security(
        domain_id,
        DataSpace::STRENGTH_ORCHESTRATOR,
        None,
        security,
    )
    .context("falha ao subir o DataSpace")?;
    build_service_from_parts(data_space, filesystem_root, registry)
}

fn build_service_from_data_space(
    data_space: DataSpace,
    filesystem_root: impl AsRef<Path>,
) -> Result<Arc<ToolCallService<DataSpace>>> {
    let filesystem_root = filesystem_root.as_ref();
    let registry = default_registry(filesystem_root)?;
    build_service_from_parts(data_space, filesystem_root, registry)
}

fn build_service_from_parts(
    data_space: DataSpace,
    filesystem_root: impl AsRef<Path>,
    registry: ToolRegistry,
) -> Result<Arc<ToolCallService<DataSpace>>> {
    let filesystem_root = filesystem_root.as_ref();
    let claims = Arc::new(
        FileClaimStore::new(&filesystem_root.join(".mcp-claims"))
            .context("falha ao abrir o store de claims")?,
    );
    let owner = OwnerId::parse(&format!("gateway-{}", std::process::id()))
        .context("falha ao criar a identidade do gateway")?;
    Ok(Arc::new(ToolCallService::with_policy_and_claims(
        data_space,
        registry,
        Arc::new(crate::policy::DistributedPolicy::default()),
        claims,
        owner,
    )))
}
