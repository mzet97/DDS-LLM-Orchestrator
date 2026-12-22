//! Ponte DDS (feature `dds`): assina `Workflow.Intent`, publica
//! `Routing.Decision` pelo `DdsWorkflowSpace` existente. Nenhum outro tópico
//! é tocado; Tasks/Plan/State continuam do `workflow-engine`.

use std::sync::Arc;

use dds_dataspace::workflow_space::{dds_impl::DdsWorkflowSpace, WorkflowSpaceApi};
use futures::StreamExt;

use crate::provider::DecisionProvider;
use crate::router::{DecisionRouter, Outcome};

/// Loop principal: um router por domínio (interlock ADR-003).
pub async fn serve<P: DecisionProvider>(
    domain: u32,
    router: DecisionRouter<P>,
    max_intents: usize,
) -> anyhow::Result<()> {
    let space = Arc::new(DdsWorkflowSpace::new(
        domain,
        dds_dataspace::workflow_space::WorkflowSpaceLimits::default(),
    )?);
    let mut intents = space.subscribe_intents();
    let mut handled = 0usize;
    tracing::info!(domain, "decision-router DDS listening on Workflow.Intent");
    while let Some(intent) = intents.next().await {
        match router.process_intent(&intent).await {
            Ok(Outcome::Decided(d)) | Ok(Outcome::ErrorDecision(d)) => {
                space.write_decision((*d).clone()).await?;
                handled += 1;
            }
            Ok(Outcome::Abstained(reason)) => {
                tracing::debug!(?reason, request_id = %intent.request_id.to_string(), "abstained");
                handled += 1;
            }
            Err(e) => {
                tracing::error!(error = %e, "audit failure while processing intent");
            }
        }
        if max_intents > 0 && handled >= max_intents {
            break;
        }
    }
    space.shutdown().await?;
    Ok(())
}
