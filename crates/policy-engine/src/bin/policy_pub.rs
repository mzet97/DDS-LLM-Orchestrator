//! `policy-pub` — Publicador CLI de `Security.PolicySnapshot` e `Security.PolicyUpdate`
//! (Bloco 0 / EXP9 — cenários de atualização incremental e rejeições negativas).
//!
//! Uso:
//!   policy-pub snapshot --dds-domain 79 --policy-id default --version 1 \
//!       --published-by policy-engine-v1 --policy-file policies.json \
//!       [--timestamp-offset-secs 0] [--hold-ms 1500]
//!
//!   policy-pub update --dds-domain 79 --policy-id default \
//!       --previous-version 1 --new-version 2 --operation ADD_RULE \
//!       --published-by policy-engine-v1 --delta-json '{"rules":...}' \
//!       [--timestamp-offset-secs 0] [--hold-ms 1500]

#[cfg(feature = "dds")]
mod app {
    use anyhow::{bail, Result};
    use dds_contract::generated::dds_llm_orchestrator::{
        SecurityPolicySnapshot, SecurityPolicyUpdate,
    };
    use dds_dataspace::api::DataSpaceApi;
    use dds_dataspace::DataSpace;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn now_ns_with_offset(offset_secs: i64) -> u64 {
        let base = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as i128)
            .unwrap_or(0);
        let shifted = base + i128::from(offset_secs) * 1_000_000_000i128;
        if shifted <= 0 {
            0
        } else {
            u64::try_from(shifted).unwrap_or(u64::MAX)
        }
    }

    pub async fn run() -> Result<()> {
        let args: Vec<String> = std::env::args().collect();
        let mode = args.get(1).map(String::as_str).unwrap_or("");
        if mode != "snapshot" && mode != "update" {
            bail!(
                "uso: policy-pub <snapshot|update> --dds-domain N --policy-id ID \
                 [--version V | --previous-version P --new-version N --operation OP --delta-json JSON] \
                 [--policy-file F | --policy-json JSON] [--published-by PUB] \
                 [--timestamp-offset-secs S] [--settle-ms MS] [--hold-ms MS]"
            );
        }

        let mut domain: u32 = 0;
        let mut policy_id = String::from("default");
        let mut version: i32 = 1;
        let mut previous_version: i32 = 1;
        let mut new_version: i32 = 2;
        let mut operation = String::from("ADD_RULE");
        let mut published_by = String::from("policy-engine-v1");
        let mut policy_file: Option<String> = None;
        let mut policy_json: Option<String> = None;
        let mut delta_json: Option<String> = None;
        let mut delta_file: Option<String> = None;
        let mut timestamp_offset_secs: i64 = 0;
        let mut settle_ms: u64 = 1_000;
        let mut hold_ms: u64 = 1_500;

        let mut i = 2;
        while i < args.len() {
            let next_val = |i: usize| -> Result<String> {
                args.get(i + 1)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("{} exige valor", args[i]))
            };
            match args[i].as_str() {
                "--dds-domain" => domain = next_val(i)?.parse()?,
                "--policy-id" => policy_id = next_val(i)?,
                "--version" => version = next_val(i)?.parse()?,
                "--previous-version" => previous_version = next_val(i)?.parse()?,
                "--new-version" => new_version = next_val(i)?.parse()?,
                "--operation" => operation = next_val(i)?,
                "--published-by" => published_by = next_val(i)?,
                "--policy-file" => policy_file = Some(next_val(i)?),
                "--policy-json" => policy_json = Some(next_val(i)?),
                "--delta-json" => delta_json = Some(next_val(i)?),
                "--delta-file" => delta_file = Some(next_val(i)?),
                "--timestamp-offset-secs" => timestamp_offset_secs = next_val(i)?.parse()?,
                "--settle-ms" => settle_ms = next_val(i)?.parse()?,
                "--hold-ms" => hold_ms = next_val(i)?.parse()?,
                other => bail!("flag desconhecida: {other}"),
            }
            i += 2;
        }

        let ds = DataSpace::new(domain, DataSpace::STRENGTH_ORCHESTRATOR)
            .map_err(|e| anyhow::anyhow!("DataSpace(domain={domain}): {e}"))?;
        if settle_ms > 0 {
            tokio::time::sleep(Duration::from_millis(settle_ms)).await;
        }

        let ts = now_ns_with_offset(timestamp_offset_secs);
        if mode == "snapshot" {
            let json = match (policy_json, policy_file) {
                (Some(j), _) => j,
                (None, Some(path)) => std::fs::read_to_string(&path)?,
                (None, None) => bail!("snapshot exige --policy-json ou --policy-file"),
            };
            let snap = SecurityPolicySnapshot {
                policy_id: policy_id.clone(),
                version,
                policy_json: json,
                published_by: published_by.clone(),
                timestamp_ns: ts,
            };
            ds.write_security_snapshot(snap)
                .await
                .map_err(|e| anyhow::anyhow!("write_security_snapshot: {e}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "event": "policy_snapshot_published",
                    "domain": domain,
                    "policy_id": policy_id,
                    "version": version,
                    "published_by": published_by,
                    "timestamp_ns": ts,
                })
            );
        } else {
            let delta = match (delta_json, delta_file) {
                (Some(j), _) => j,
                (None, Some(path)) => std::fs::read_to_string(&path)?,
                (None, None) => bail!("update exige --delta-json ou --delta-file"),
            };
            let upd = SecurityPolicyUpdate {
                policy_id: policy_id.clone(),
                previous_version,
                new_version,
                operation: operation.clone(),
                rule_delta_json: delta,
                published_by: published_by.clone(),
                timestamp_ns: ts,
            };
            ds.write_security_update(upd)
                .await
                .map_err(|e| anyhow::anyhow!("write_security_update: {e}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "event": "policy_update_published",
                    "domain": domain,
                    "policy_id": policy_id,
                    "previous_version": previous_version,
                    "new_version": new_version,
                    "operation": operation,
                    "published_by": published_by,
                    "timestamp_ns": ts,
                })
            );
        }

        if hold_ms > 0 {
            tokio::time::sleep(Duration::from_millis(hold_ms)).await;
        }
        Ok(())
    }
}

#[cfg(feature = "dds")]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    app::run().await
}

#[cfg(not(feature = "dds"))]
fn main() {
    eprintln!("policy-pub exige compilacao com `--features dds`");
}
