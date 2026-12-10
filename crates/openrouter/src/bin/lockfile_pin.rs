//! Fixa um endpoint por modelo e gera o lockfile experimental congelado (M5).
//!
//! Uso:
//!   lockfile-pin --capabilities <model_capabilities.json> \
//!                --catalog <models.openrouter.toml> \
//!                --out <experimental_lock.json> \
//!                [--min-max-output <tokens>] [--require-param <nome>]...
//!
//! A seleção segue `openrouter::discovery::select_endpoint`: disponibilidade,
//! parâmetros exigidos, limites e, só então, capacidade e preço — nunca apenas
//! o menor preço. O lockfile é selado com hash e validado.

use anyhow::{Context, Result};
use openrouter::discovery::{select_endpoint, EndpointCriteria, ExperimentalLockfile, LockEntry};

#[derive(serde::Deserialize)]
struct CapabilitiesFile {
    entries: Vec<LockEntry>,
}

fn main() -> Result<()> {
    let mut capabilities_path = String::new();
    let mut catalog_path = String::new();
    let mut out_path = String::new();
    let mut catalog_revision: u32 = 1;
    let mut criteria = EndpointCriteria::default();

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--capabilities" => capabilities_path = args.next().context("--capabilities")?,
            "--catalog" => catalog_path = args.next().context("--catalog")?,
            "--out" => out_path = args.next().context("--out")?,
            "--catalog-revision" => {
                catalog_revision = args.next().context("--catalog-revision")?.parse()?
            }
            "--min-max-output" => {
                criteria.min_max_output_tokens =
                    Some(args.next().context("--min-max-output")?.parse()?)
            }
            "--min-context" => {
                criteria.min_context_length = Some(args.next().context("--min-context")?.parse()?)
            }
            "--require-param" => criteria
                .required_parameters
                .push(args.next().context("--require-param")?),
            other => anyhow::bail!("argumento desconhecido: {other}"),
        }
    }
    if capabilities_path.is_empty() || catalog_path.is_empty() || out_path.is_empty() {
        anyhow::bail!("uso: --capabilities <json> --catalog <toml> --out <json>");
    }

    let catalog_text = std::fs::read_to_string(&catalog_path)
        .with_context(|| format!("catalogo ausente: {catalog_path}"))?;
    let catalog = openrouter::ModelCatalog::from_toml(&catalog_text)
        .map_err(|e| anyhow::anyhow!("catalogo invalido: {e}"))?;

    let caps_text = std::fs::read_to_string(&capabilities_path)
        .with_context(|| format!("capacidades ausentes: {capabilities_path}"))?;
    let caps: CapabilitiesFile = serde_json::from_str(&caps_text)?;

    let mut entries = caps.entries;
    let mut unpinned = Vec::new();
    for entry in entries.iter_mut() {
        let Some(caps) = entry.capabilities.as_ref() else {
            unpinned.push(entry.role.clone());
            continue;
        };
        match select_endpoint(&caps.endpoints, &criteria) {
            Some(chosen) => {
                entry.pinned_endpoint_tag = chosen.tag.clone();
                entry.provider_slug = chosen.provider_name.clone();
                entry.fallback_policy = Some("no-fallback".to_string());
                entry.catalog_revision = Some(catalog_revision);
                entry.selection_rationale = Some(format!(
                    "criterios: status disponivel, parametros exigidos {:?}, min_max_output {:?}; desempate por capacidade e preco; escolhido {} ({})",
                    criteria.required_parameters,
                    criteria.min_max_output_tokens,
                    chosen.tag.clone().unwrap_or_else(|| "?".into()),
                    chosen.provider_name.clone().unwrap_or_else(|| "?".into()),
                ));
            }
            None => unpinned.push(entry.role.clone()),
        }
    }
    if !unpinned.is_empty() {
        anyhow::bail!("nenhum endpoint atende aos criterios nos papéis: {unpinned:?}");
    }

    let lock = ExperimentalLockfile {
        schema: ExperimentalLockfile::SCHEMA.to_string(),
        revision: 1,
        created_at_unix_ns: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0),
        catalog_path: catalog_path.clone(),
        catalog_hash: catalog.hash(),
        allow_model_fallback: catalog.openrouter.allow_model_fallback,
        allow_cross_tier_fallback: catalog
            .experiments
            .allow_cross_tier_fallback_in_confirmatory,
        entries,
        hash: String::new(),
    }
    .sealed();

    lock.verify()
        .map_err(|e| anyhow::anyhow!("lockfile invalido: {e}"))?;
    lock.validate_pinned()
        .map_err(|e| anyhow::anyhow!("congelamento de endpoint invalido: {e}"))?;

    std::fs::write(&out_path, serde_json::to_string_pretty(&lock)? + "\n")?;
    println!("lockfile: {out_path}");
    println!("hash: {}", lock.hash);
    for e in &lock.entries {
        println!(
            "  {} -> {} @ {} ({})",
            e.role,
            e.resolved_id,
            e.pinned_endpoint_tag.clone().unwrap_or_default(),
            e.provider_slug.clone().unwrap_or_default()
        );
    }
    Ok(())
}
