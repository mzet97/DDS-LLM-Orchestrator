//! Configuração tipada do binário (clap; segredo só do ambiente).

use std::time::Duration;

use crate::provider::openai::OpenAiConfig;
use crate::router::{Mode, RouterConfig};

/// Argumentos CLI do `decision-router`.
#[derive(Debug, Clone, clap::Parser)]
#[command(
    name = "decision-router",
    about = "Frontier Decision Router Rust (POLICY_V7/Q12 v2 -> Routing.Decision)"
)]
pub struct Args {
    /// shadow (default, não materializa) ou active (exige calibration).
    #[arg(long, default_value = "shadow")]
    pub mode: String,
    /// Domínio DDS (<= 232, isolado por ambiente).
    #[arg(long, default_value_t = 231)]
    pub domain: u32,
    /// Provedor: mock (offline) ou openai (exige --allow-paid-api + chave).
    #[arg(long, default_value = "mock")]
    pub provider: String,
    /// Autorização explícita para gastar créditos da API.
    #[arg(long)]
    pub allow_paid_api: bool,
    #[arg(long, default_value = "gpt-6-luna")]
    pub model: String,
    #[arg(long, default_value = "https://api.openai.com")]
    pub base_url: String,
    /// none (default) ou low — ver ADR/documentação de reasoning.
    #[arg(long, default_value = "none")]
    pub reasoning_effort: String,
    #[arg(long, default_value_t = 30_000)]
    pub timeout_ms: u64,
    #[arg(long, default_value_t = 512)]
    pub max_output_tokens: u32,
    #[arg(long, default_value_t = 3)]
    pub max_retries: u32,
    /// Teto de gasto da campanha em micro-USD (0 = sem teto configurado;
    /// no modo openai sem --allow-paid-api nada é chamado).
    #[arg(long, default_value_t = 0)]
    pub budget_micro_usd: u64,
    /// Obrigatória no modo active; deve igualar o pin do wf-run.
    #[arg(long, default_value = "")]
    pub calibration_revision: String,
    /// Arquivo JSONL de audit (opcional).
    #[arg(long)]
    pub audit_path: Option<std::path::PathBuf>,
    /// Processa UMA intenção (JSON do tipo WorkflowIntent mock) e sai —
    /// caminho offline/DDS-free para smoke e harness.
    #[arg(long)]
    pub intent_json: Option<std::path::PathBuf>,
    /// Máximo de intenções no modo DDS (0 = ilimitado até Ctrl-C).
    #[arg(long, default_value_t = 0)]
    pub max_intents: usize,
}

/// Configuração validada pronta para construir provider + router.
#[derive(Debug, Clone)]
pub struct ValidatedConfig {
    pub router: RouterConfig,
    pub openai: OpenAiConfig,
    pub mode: Mode,
}

impl Args {
    pub fn validate(&self) -> anyhow::Result<ValidatedConfig> {
        let mode = match self.mode.as_str() {
            "shadow" => Mode::Shadow,
            "active" => Mode::Active,
            other => anyhow::bail!("--mode inválido: {other} (shadow|active)"),
        };
        if self.domain > 232 {
            anyhow::bail!("--domain deve ser <= 232 (isolamento DDS)");
        }
        if !matches!(self.provider.as_str(), "mock" | "openai") {
            anyhow::bail!("--provider inválido (mock|openai)");
        }
        if self.provider == "openai" && !self.allow_paid_api {
            anyhow::bail!(
                "--provider openai exige --allow-paid-api (gasto explícito, nunca automático)"
            );
        }
        if !matches!(self.reasoning_effort.as_str(), "none" | "low") {
            anyhow::bail!("--reasoning-effort deve ser none|low neste MVP");
        }
        let expected_calibration = crate::wire::calibration_revision_for(
            &crate::policy::policy_sha256(),
            &crate::policy::questions_digest_v2(),
        );
        if mode == Mode::Active {
            if self.calibration_revision.is_empty() {
                anyhow::bail!(
                    "--mode active exige --calibration-revision (esperado para esta build: {expected_calibration})"
                );
            }
            if self.calibration_revision != expected_calibration {
                anyhow::bail!(
                    "--calibration-revision diverge da configuração calculada ({expected_calibration}); recusando publicar como active"
                );
            }
        }
        Ok(ValidatedConfig {
            mode,
            router: RouterConfig {
                mode,
                calibration_revision: self.calibration_revision.clone(),
                model_requested: self.model.clone(),
                ..RouterConfig::default()
            },
            openai: OpenAiConfig {
                base_url: self.base_url.clone(),
                model: self.model.clone(),
                reasoning_effort: self.reasoning_effort.clone(),
                timeout: Duration::from_millis(self.timeout_ms),
                max_output_tokens: self.max_output_tokens,
                max_retries: self.max_retries,
                budget_micro_usd: self.budget_micro_usd,
                ..OpenAiConfig::default()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn defaults_are_shadow_mock_offline() {
        let a = Args::try_parse_from(["decision-router"]).unwrap();
        let v = a.validate().unwrap();
        assert_eq!(v.mode, Mode::Shadow);
        assert_eq!(a.provider, "mock");
    }

    #[test]
    fn openai_without_allow_paid_is_rejected() {
        let a = Args::try_parse_from(["decision-router", "--provider", "openai"]).unwrap();
        assert!(a.validate().is_err());
    }

    #[test]
    fn active_requires_exact_calibration() {
        let a = Args::try_parse_from(["decision-router", "--mode", "active"]).unwrap();
        assert!(a.validate().is_err());
        let rev = crate::wire::calibration_revision_for(
            &crate::policy::policy_sha256(),
            &crate::policy::questions_digest_v2(),
        );
        let a = Args::try_parse_from([
            "decision-router",
            "--mode",
            "active",
            "--calibration-revision",
            &rev,
        ])
        .unwrap();
        assert!(a.validate().is_ok());
    }

    #[test]
    fn domain_above_232_rejected() {
        let a = Args::try_parse_from(["decision-router", "--domain", "300"]).unwrap();
        assert!(a.validate().is_err());
    }
}
