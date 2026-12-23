//! Painel 3.7 Modelos GGUF (inventário SHA-256): diretório + manifesto,
//! banner de progresso do worker real, 4 cards de resumo, filtros por status,
//! tabela calculado × manifesto com ações e rodapé do motor de checksum.
//!
//! Só dados reais: engine `sha2` (nada de BLAKE3/AVX-512/OpenSSL), hostname e
//! filesystem via libc, sem tópico DDS nem lease de verificador (o painel é
//! local — esses itens do mockup não existem e ficam FORA).

use crate::kit;
use crate::models::{ManifestStatus, ModelsState};
use crate::panel_header::panel_header;
use crate::theme;
use eframe::egui;

pub fn show(ui: &mut egui::Ui, state: &mut ModelsState) {
    panel_header(
        ui,
        "SEC 3.7 · CATÁLOGO CLOUD M1 & AUDITORIA GGUF",
        "3.7 Catálogo Cloud & Modelos GGUF",
        "Catálogo versionado OpenRouter M1 (planner + 4 tiers fail-closed) e auditoria SHA-256 de artefatos GGUF locais.",
    );
    ui.horizontal(|ui| {
        kit::badge(ui, "MANIFESTO SHA-256", theme::PRIMARY_FIXED_DIM);
        kit::badge(
            ui,
            &format!("STORAGE-HOST: {}", hostname()),
            theme::ON_SURFACE_VARIANT,
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Exportar Relatório").clicked() {
                state.export_report();
            }
            let verify = ui.add_enabled(
                !state.list.is_empty() && !state.is_busy(),
                egui::Button::new("↻ Verificar Tudo"),
            );
            if verify.clicked() {
                state.verify_all();
            }
        });
    });
    ui.add_space(theme::SPACE_SM);

    state.poll();
    if state.is_busy() {
        ui.ctx().request_repaint();
    }

    show_cloud_catalog(ui, &state.cloud_catalog);
    ui.add_space(theme::SPACE_SM);
    show_directory(ui, state);
    show_progress(ui, state);
    show_cards(ui, state);
    show_artifacts(ui, state);
    show_table(ui, state);
}

fn show_cloud_catalog(ui: &mut egui::Ui, cat: &crate::cloud_catalog::CloudCatalogView) {
    egui::Frame::NONE
        .fill(theme::SURFACE_CONTAINER)
        .stroke(egui::Stroke::new(1.0, theme::SURFACE_HIGHEST))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS_MD as u8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("CATÁLOGO CLOUD OPENROUTER (M1 — FAIL-CLOSED)")
                        .monospace()
                        .small()
                        .strong()
                        .color(theme::PRIMARY_FIXED_DIM),
                );
                kit::badge(
                    ui,
                    if cat.openrouter_key_present {
                        "OPENROUTER_API_KEY OK"
                    } else {
                        "SEM OPENROUTER_API_KEY"
                    },
                    if cat.openrouter_key_present {
                        theme::OK
                    } else {
                        theme::STALE
                    },
                );
                kit::badge(
                    ui,
                    if cat.live_requests_enabled {
                        "LIVE: ON"
                    } else {
                        "LIVE: OFF (SAFE)"
                    },
                    if cat.live_requests_enabled {
                        theme::WARN
                    } else {
                        theme::OK
                    },
                );
                kit::badge(
                    ui,
                    if cat.require_budget {
                        "LEDGER: FAIL-CLOSED"
                    } else {
                        "LEDGER: OPEN"
                    },
                    theme::PRIMARY_FIXED_DIM,
                );
            });
            ui.add_space(theme::SPACE_XS);
            ui.label(
                egui::RichText::new(format!(
                    "Planner: {} ({}) · Endpoint: {} · Limites: max_parallel={} · max_in={} · max_out={} · QoS: sempre definido pelo chamador",
                    cat.planner_model,
                    cat.planner_schema,
                    cat.base_url,
                    cat.max_parallel_nodes,
                    cat.max_input_tokens,
                    cat.max_output_tokens,
                ))
                .monospace()
                .small()
                .color(theme::ON_SURFACE_VARIANT),
            );
            if let Some(src) = &cat.source_path {
                ui.label(
                    egui::RichText::new(format!("Fonte: {src}"))
                        .monospace()
                        .small()
                        .color(theme::OUTLINE),
                );
            }
            ui.add_space(theme::SPACE_XS);
            ui.horizontal_wrapped(|ui| {
                for entry in &cat.tiers {
                    kit::badge(
                        ui,
                        &format!("[{}] {} ({})", entry.tier.to_uppercase(), entry.model, entry.role),
                        theme::ON_SURFACE_VARIANT,
                    );
                }
            });
        });
}

mod models_artifacts;
mod models_cards;
mod models_directory;
mod models_helpers;
mod models_progress;
mod models_table;

use models_artifacts::show_artifacts;
use models_cards::show_cards;
use models_directory::show_directory;
use models_helpers::{caption, fmt_gb2, fmt_hhmmss, hostname, short_sha};
use models_progress::show_progress;
use models_table::show_table;

#[cfg(test)]
mod tests;
