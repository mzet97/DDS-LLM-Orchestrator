//! Handlers de servicos/catalogo/presets/dashboard/hardware.
//!
//! P1-4 (review 2026-12-18): todo handler que toca processo filho ou
//! arquivo (start/stop/restart, logs, presets, dashboard) roda em
//! `crate::server::blocking_response`, fora da worker thread do runtime.
//! `stop_service` espera o filho sair (até 10 s) com a trava do mapa de
//! processos segurada: na worker thread, um stop lento atrasava todas as
//! outras requisições do painel.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::catalog::{get_service_catalog, OverrideValue};
use crate::hardware::hardware_summary;
use crate::presets::get_presets;
use crate::server::{AppState, HandlerError};

pub(crate) async fn status_all(State(state): State<Arc<AppState>>) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || Ok(Json(json!(supervisor.list_status())))).await
}

pub(crate) async fn service_status(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || Ok(Json(json!(supervisor.status(&name))))).await
}

#[derive(Deserialize, Default)]
pub(crate) struct OverridesBody {
    #[serde(default, flatten)]
    overrides: BTreeMap<String, OverrideValue>,
}

pub(crate) async fn service_start(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    body: Option<Json<OverridesBody>>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    let overrides = body.map(|Json(b)| b.overrides).unwrap_or_default();
    crate::server::blocking_response(move || {
        let catalog = get_service_catalog(supervisor.config());
        let definition = catalog
            .get(&name)
            .ok_or_else(|| HandlerError::not_found("Servico nao encontrado no catalogo"))?;
        supervisor
            .start_service(definition, &overrides)
            .map(|status| Json(json!(status)))
            .map_err(|e| HandlerError::internal(e.to_string()))
    })
    .await
}

pub(crate) async fn service_stop(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || {
        supervisor
            .stop_service(&name)
            .map(|status| Json(json!(status)))
            .map_err(|e| HandlerError::not_found(e.to_string()))
    })
    .await
}

pub(crate) async fn service_restart(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || {
        supervisor
            .restart_service(&name)
            .map(|status| Json(json!(status)))
            .map_err(|e| HandlerError::not_found(e.to_string()))
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct LinesQuery {
    lines: Option<usize>,
}

pub(crate) async fn service_logs(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<LinesQuery>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    // Lê o log inteiro do serviço (pode ser grande) — fora do runtime.
    crate::server::blocking_response(move || {
        let lines = supervisor.get_logs(&name, q.lines.unwrap_or(100));
        Ok(Json(json!({"name": name, "lines": lines})))
    })
    .await
}

pub(crate) async fn service_clear_logs(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || {
        supervisor
            .clear_logs(&name)
            .map_err(|e| HandlerError::not_found(e.to_string()))?;
        Ok(Json(json!({"name": name, "cleared": true})))
    })
    .await
}

pub(crate) async fn stop_all(State(state): State<Arc<AppState>>) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || {
        supervisor.stop_all();
        Ok(Json(json!({"stopped": true})))
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct AgentsBody {
    count: Option<usize>,
    engine: Option<String>,
    slots: Option<i64>,
    model: Option<String>,
}

pub(crate) async fn agents_start(
    State(state): State<Arc<AppState>>,
    body: Option<Json<AgentsBody>>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || {
        let body = body.map(|Json(b)| b).unwrap_or(AgentsBody {
            count: None,
            engine: None,
            slots: None,
            model: None,
        });
        supervisor
            .start_agents_with_model(
                body.count.unwrap_or(1),
                body.engine.as_deref().unwrap_or("dds-gateway"),
                body.slots.unwrap_or(8),
                body.model.as_deref(),
            )
            .map(|statuses| Json(json!(statuses)))
            .map_err(|e| HandlerError::internal(e.to_string()))
    })
    .await
}

pub(crate) async fn agents_stop_all(State(state): State<Arc<AppState>>) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || {
        Ok(Json(json!({"stopped": supervisor.stop_all_agents()})))
    })
    .await
}

pub(crate) async fn presets_list() -> Json<Value> {
    Json(json!(get_presets()
        .iter()
        .map(|p| json!({"id": p.id, "name": p.name, "description": p.description}))
        .collect::<Vec<_>>()))
}

pub(crate) async fn preset_apply(
    State(state): State<Arc<AppState>>,
    Path(preset_id): Path<String>,
) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || {
        supervisor
            .apply_preset(&preset_id)
            .map(|statuses| Json(json!(statuses)))
            .map_err(|e| HandlerError::not_found(e.to_string()))
    })
    .await
}

pub(crate) async fn catalog_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    // Só monta a partir da configuração; não toca disco nem processo.
    let catalog = get_service_catalog(state.supervisor.config());
    Json(json!(catalog
        .values()
        .map(|s| json!({
            "name": s.name,
            "display_name": s.display_name,
            "description": s.description,
            "category": s.category,
            "depends_on": s.depends_on,
            "tags": s.tags,
            "overridable_args": s.overridable_args,
        }))
        .collect::<Vec<_>>()))
}

pub(crate) async fn dashboard(State(state): State<Arc<AppState>>) -> Response {
    let supervisor = Arc::clone(&state.supervisor);
    crate::server::blocking_response(move || Ok(Json(supervisor.dashboard_summary()))).await
}

pub(crate) async fn hardware() -> Response {
    // `hardware_summary` lê /proc e faz `Command::output` de `nvidia-smi`/
    // `rocm-smi` (com um sleep de 20 ms): bloqueante por natureza.
    match crate::server::blocking(hardware_summary).await {
        Ok(value) => Json(value).into_response(),
        Err(status) => crate::server::err(status, "falha ao coletar hardware"),
    }
}
