//! Binário `decision-router`.
//!
//! Offline (default): `--provider mock`, sem rede, sem chave.
//! Live: `--provider openai --allow-paid-api` + `OPENAI_API_KEY` no ambiente.
//! DDS: compilar com `--features dds` (CYCLONEDDS_STATIC=1 neste workspace).

use anyhow::Result;
use clap::Parser;
use decision_router::audit::AuditSink;
use decision_router::config::Args;
use decision_router::contract::Q12Decision;
use decision_router::provider::openai::OpenAiProvider;
use decision_router::provider::MockProvider;
use decision_router::DecisionRouter;
#[cfg(not(feature = "dds"))]
use decision_router::Outcome;

fn mock_decision() -> Q12Decision {
    Q12Decision {
        qos_profile: "QI_BALANCED".into(),
        needs_planning: false,
        complexity: 1,
        urgency: 0,
        cap__rust_refactor: false,
        cap__python_refactor: false,
        cap__unit_testing: false,
        cap__security_audit: false,
        cap__code_review: false,
        cap__research: false,
        cap__summarization: false,
        cap__translation: false,
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let validated = args.validate()?;
    let audit = match &args.audit_path {
        Some(p) => AuditSink::open(p)?,
        None => AuditSink::disabled(),
    };

    // Fail-fast de política: digest/invariantes antes de qualquer chamada.
    for (name, ok) in decision_router::policy::verify_invariants() {
        if !ok {
            anyhow::bail!("invariante POLICY_V7 falhou: {name}");
        }
    }
    assert_eq!(
        decision_router::policy::questions_digest_v2(),
        decision_router::policy::EXPECTED_QUESTIONS_DIGEST_V2,
        "questions_digest(2) divergiu do pin — recusando iniciar"
    );

    #[cfg(feature = "dds")]
    if args.intent_json.is_some() {
        anyhow::bail!("--intent-json só no build sem `dds` (tipos gerados não são o DTO JSON)");
    }
    #[cfg(not(feature = "dds"))]
    if let Some(path) = &args.intent_json {
        let raw = std::fs::read_to_string(path)?;
        let intent: dds_contract::workflow::dds_llm_workflow_v1::WorkflowIntent =
            serde_json::from_str(&raw)?;
        let outcome = match args.provider.as_str() {
            "openai" => {
                let p = OpenAiProvider::from_env(validated.openai.clone())?;
                DecisionRouter::new(validated.router.clone(), p, audit)
                    .process_intent(&intent)
                    .await?
            }
            _ => {
                DecisionRouter::new(
                    validated.router.clone(),
                    MockProvider::new(mock_decision()),
                    audit,
                )
                .process_intent(&intent)
                .await?
            }
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "outcome": outcome_name(&outcome),
                "decision": decision_json(&outcome),
            }))?
        );
        return Ok(());
    }

    #[cfg(feature = "dds")]
    {
        match args.provider.as_str() {
            "openai" => {
                let p = OpenAiProvider::from_env(validated.openai.clone())?;
                let router = DecisionRouter::new(validated.router.clone(), p, audit);
                decision_router::dds::serve(args.domain, router, args.max_intents).await
            }
            _ => {
                let router = DecisionRouter::new(
                    validated.router.clone(),
                    MockProvider::new(mock_decision()),
                    audit,
                );
                decision_router::dds::serve(args.domain, router, args.max_intents).await
            }
        }
    }
    #[cfg(not(feature = "dds"))]
    {
        anyhow::bail!(
            "build sem feature `dds`: use --intent-json para o caminho offline ou compile com --features dds"
        );
    }
}

#[cfg(not(feature = "dds"))]
fn outcome_name(o: &Outcome) -> &'static str {
    match o {
        Outcome::Decided(_) => "DECIDED",
        Outcome::ErrorDecision(_) => "ERROR",
        Outcome::Abstained(_) => "ABSTAINED",
    }
}

#[cfg(not(feature = "dds"))]
fn decision_json(o: &Outcome) -> serde_json::Value {
    match o {
        Outcome::Decided(d) | Outcome::ErrorDecision(d) => {
            serde_json::to_value(d.as_ref()).unwrap_or(serde_json::Value::Null)
        }
        Outcome::Abstained(r) => serde_json::json!({"reason": format!("{r:?}")}),
    }
}

// No build DDS o caminho `--intent-json` é recusado (tipos gerados),
// por isso não há variante DDS deste resumo.
