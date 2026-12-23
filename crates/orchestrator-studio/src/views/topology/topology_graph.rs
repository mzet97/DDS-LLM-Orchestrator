//! Visão em grafo interativo dos nós DDS (3.11 Topologia DDS).
//!
//! Exibe o barramento DDS central (`DDS BUS · DOM <N>`) cercado pelos nós reais
//! descobertos no domínio (Studio GUI, nós `Studio.NodePresence`, clientes ativos
//! em `Tasks`, agentes `AgentRegistry`, servidores `ServerStatus` e `Tool Gateway`),
//! ligados por arestas curvas direcionadas com rótulos de tópico.
//!
//! Interatividade:
//! - Clique em qualquer nó → seleciona em `ASSINANTE SELECIONADO`;
//! - Arraste qualquer nó → reposiciona livremente (`dds.graph_offsets`);
//! - Hover em um nó → destaca o nó e todas as arestas incidentes.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
struct GraphNode {
    key: String,
    title: String,
    subtitle: String,
    badge: Option<String>,
    accent: egui::Color32,
    alive: bool,
    radius: f32,
    pos: egui::Pos2,
    is_hub: bool,
}

#[derive(Clone)]
struct GraphEdge {
    from: String,
    to: String,
    label: String,
    color: egui::Color32,
    dashed: bool,
    bidirectional: bool,
    curve_offset: f32,
}

/// Desenha o grafo interativo dos nós e tópicos DDS em tempo real.
pub(super) fn draw_graph(ui: &mut egui::Ui, dds: &mut DdsState, discovery: &DiscoveryState) {
    let height = 470.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click_and_drag(),
    );
    let painter = ui.painter_at(rect);

    // Fundo + grade de pontos 18 px
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(theme::RADIUS_MD as u8),
        theme::SURFACE_LOW,
    );
    let mut gy = 12.0;
    while gy < rect.height() - 30.0 {
        let mut gx = 12.0;
        while gx < rect.width() {
            painter.circle_filled(
                egui::pos2(rect.left() + gx, rect.top() + gy),
                1.0,
                theme::OUTLINE_VARIANT,
            );
            gx += 18.0;
        }
        gy += 18.0;
    }
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(theme::RADIUS_MD as u8),
        egui::Stroke::new(1.0, theme::SURFACE_HIGHEST),
        egui::StrokeKind::Inside,
    );

    let footer_h = 30.0;
    let canvas = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 14.0, rect.top() + 14.0),
        egui::pos2(rect.right() - 14.0, rect.bottom() - footer_h - 10.0),
    );
    let center = canvas.center();
    let rx = (canvas.width() * 0.36).clamp(170.0, 390.0);
    let ry = (canvas.height() * 0.38).clamp(115.0, 175.0);
    let now = now_unix_ns();

    let (mut nodes, edges) = build_graph_model(dds, discovery, center, rx, ry, now);

    // Aplica deslocamentos manuais (drag) mantendo nós dentro do canvas.
    for node in &mut nodes {
        if let Some([dx, dy]) = dds.graph_offsets.get(&node.key) {
            let x = (node.pos.x + *dx).clamp(canvas.left() + 56.0, canvas.right() - 56.0);
            let y = (node.pos.y + *dy).clamp(canvas.top() + 36.0, canvas.bottom() - 36.0);
            node.pos = egui::pos2(x, y);
        }
    }

    // Interação: drag & click
    if response.drag_started() {
        if let Some(pointer) = response.interact_pointer_pos() {
            dds.graph_dragging = hit_test_node(&nodes, pointer);
            if let Some(ref k) = dds.graph_dragging {
                dds.mesh_selected = Some(k.clone());
            }
        }
    }
    if response.dragged() {
        if let Some(ref dragging) = dds.graph_dragging {
            let delta = response.drag_delta();
            let entry = dds
                .graph_offsets
                .entry(dragging.clone())
                .or_insert([0.0, 0.0]);
            entry[0] += delta.x;
            entry[1] += delta.y;
        }
    }
    if response.drag_stopped() {
        dds.graph_dragging = None;
    }
    if response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            dds.mesh_selected = hit_test_node(&nodes, pointer);
        }
    }

    let hovered = response
        .hover_pos()
        .and_then(|pos| hit_test_node(&nodes, pos));
    let focus_key = hovered.as_deref().or(dds.mesh_selected.as_deref());

    let pos_by_key: BTreeMap<&str, (egui::Pos2, f32)> = nodes
        .iter()
        .map(|n| (n.key.as_str(), (n.pos, n.radius)))
        .collect();

    // 1) Arestas direcionadas curvas
    for edge in &edges {
        let (Some(&(p0, r0)), Some(&(p1, r1))) = (
            pos_by_key.get(edge.from.as_str()),
            pos_by_key.get(edge.to.as_str()),
        ) else {
            continue;
        };
        let is_focus = focus_key.is_none_or(|fk| fk == edge.from || fk == edge.to);
        let color = if is_focus {
            edge.color
        } else {
            theme::tint(edge.color, 55)
        };
        let width = if is_focus && focus_key.is_some() {
            2.2
        } else {
            1.4
        };
        draw_curved_edge(&painter, p0, r0, p1, r1, edge, color, width, is_focus);
    }

    // 2) Nós (hub central + participantes)
    for node in &nodes {
        let is_selected = dds.mesh_selected.as_deref() == Some(node.key.as_str());
        let is_hovered = hovered.as_deref() == Some(node.key.as_str());
        draw_graph_node(&painter, node, is_selected, is_hovered);
    }

    // Dica de interação no canto superior esquerdo
    painter.text(
        egui::pos2(rect.left() + 14.0, rect.top() + 8.0),
        egui::Align2::LEFT_TOP,
        "Arraste os nós para reorganizar · Clique para inspecionar",
        egui::FontId::monospace(8.5),
        theme::OUTLINE,
    );

    // Rodapé do grafo
    let footer = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 1.0, rect.bottom() - footer_h),
        egui::pos2(rect.right() - 1.0, rect.bottom() - 1.0),
    );
    painter.rect_filled(
        footer,
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: 6,
            se: 6,
        },
        theme::SURFACE_HIGH,
    );
    painter.text(
        egui::pos2(footer.left() + 12.0, footer.center().y),
        egui::Align2::LEFT_CENTER,
        format!(
            "GRAFO: {} nós · {} arestas · Tasks {} · TaskOutput {} · ToolCall {}",
            nodes.len(),
            edges.len(),
            dds.snapshot.tasks.len(),
            dds.snapshot.task_outputs.len(),
            dds.snapshot.tools.len(),
        ),
        egui::FontId::monospace(9.0),
        theme::OUTLINE,
    );
    let converged = snapshot_has_data(&dds.snapshot)
        || !discovery.nodes.is_empty()
        || !discovery.agents.is_empty();
    painter.text(
        egui::pos2(footer.right() - 12.0, footer.center().y),
        egui::Align2::RIGHT_CENTER,
        if converged {
            "✓ GRAFO ATIVO (PRESENÇA DDS REAL)"
        } else {
            "○ AGUARDANDO PARTICIPANTES NO DOMÍNIO"
        },
        egui::FontId::monospace(9.0),
        if converged { theme::OK } else { theme::STALE },
    );
}

fn hit_test_node(nodes: &[GraphNode], pointer: egui::Pos2) -> Option<String> {
    nodes
        .iter()
        .rev()
        .find(|n| n.pos.distance(pointer) <= n.radius + 8.0)
        .map(|n| n.key.clone())
}

fn build_graph_model(
    dds: &DdsState,
    discovery: &DiscoveryState,
    center: egui::Pos2,
    rx: f32,
    ry: f32,
    now: u64,
) -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    let total_msgs = dds.snapshot.tasks.len()
        + dds.snapshot.task_outputs.len()
        + dds.snapshot.agents.len()
        + dds.snapshot.tools.len()
        + dds.snapshot.metrics.len()
        + dds.snapshot.discoveries.len()
        + dds.snapshot.studio_nodes.len();

    // Hub central: Barramento DDS
    nodes.push(GraphNode {
        key: String::from("bus"),
        title: format!("DDS BUS · DOM {}", dds.domain),
        subtitle: format!("19 tópicos · {total_msgs} msgs"),
        badge: Some(String::from("3.2.0")),
        accent: theme::PRIMARY_CONTAINER,
        alive: true,
        radius: 44.0,
        pos: center,
        is_hub: true,
    });

    // Lado esquerdo: Studio GUI + Nós Studio + Clientes ativos em Tasks
    let mut left_specs: Vec<(GraphNode, GraphEdge)> = Vec::new();

    left_specs.push((
        GraphNode {
            key: String::from("station"),
            title: String::from("Studio GUI"),
            subtitle: format!("observador · {}s", dds.window_secs),
            badge: Some(String::from("LOCAL")),
            accent: theme::PRIMARY_CONTAINER,
            alive: true,
            radius: 30.0,
            pos: center,
            is_hub: false,
        },
        GraphEdge {
            from: String::from("bus"),
            to: String::from("station"),
            label: String::from("read-only"),
            color: theme::PRIMARY_CONTAINER,
            dashed: true,
            bidirectional: false,
            curve_offset: -14.0,
        },
    ));

    let target_url = discovery.selected_url().unwrap_or_default();
    let mut seen_nodes = BTreeSet::new();
    for node in &discovery.nodes {
        seen_nodes.insert(node.node_id.clone());
        let alive = node.is_alive(now);
        let age = node.age_secs(now);
        let key = format!("node:{}", node.node_id);
        left_specs.push((
            GraphNode {
                key: key.clone(),
                title: short_host(&node.url),
                subtitle: format!("HB {age}s · studio-node"),
                badge: if node.url == target_url {
                    Some(String::from("ALVO"))
                } else {
                    None
                },
                accent: if alive { theme::OK } else { theme::STALE },
                alive,
                radius: 28.0,
                pos: center,
                is_hub: false,
            },
            GraphEdge {
                from: key,
                to: String::from("bus"),
                label: String::from("NodePresence"),
                color: if alive { theme::OK } else { theme::STALE },
                dashed: false,
                bidirectional: true,
                curve_offset: 12.0,
            },
        ));
    }
    for row in &dds.snapshot.studio_nodes {
        if seen_nodes.contains(&row.node_id) {
            continue;
        }
        let key = format!("node:{}", row.node_id);
        left_specs.push((
            GraphNode {
                key: key.clone(),
                title: short_host(&row.url),
                subtitle: String::from("studio-node (janela)"),
                badge: None,
                accent: theme::OK,
                alive: true,
                radius: 28.0,
                pos: center,
                is_hub: false,
            },
            GraphEdge {
                from: key,
                to: String::from("bus"),
                label: String::from("NodePresence"),
                color: theme::OK,
                dashed: false,
                bidirectional: true,
                curve_offset: 12.0,
            },
        ));
    }

    // Clientes distintos observados em Tasks
    let mut client_counts: BTreeMap<String, usize> = BTreeMap::new();
    for task in &dds.snapshot.tasks {
        if !task.client_id.trim().is_empty() {
            *client_counts.entry(task.client_id.clone()).or_insert(0) += 1;
        }
    }
    for (cid, count) in client_counts.iter().take(4) {
        let key = format!("client:{cid}");
        left_specs.push((
            GraphNode {
                key: key.clone(),
                title: cid.clone(),
                subtitle: format!("{count} task(s) pub"),
                badge: Some(String::from("CLIENT")),
                accent: theme::AUTH,
                alive: true,
                radius: 25.0,
                pos: center,
                is_hub: false,
            },
            GraphEdge {
                from: key,
                to: String::from("bus"),
                label: format!("Tasks ({count})"),
                color: theme::AUTH,
                dashed: false,
                bidirectional: false,
                curve_offset: -12.0,
            },
        ));
    }

    place_arc(&mut left_specs, center, rx, ry, 128.0, 232.0);
    for (n, e) in left_specs {
        nodes.push(n);
        edges.push(e);
    }

    // Lado direito: Agentes DDS + Servidores de Inferência + Tool Gateway
    let mut right_specs: Vec<(GraphNode, GraphEdge)> = Vec::new();
    let mut seen_agents = BTreeSet::new();
    let mut tasks_per_agent: BTreeMap<&str, usize> = BTreeMap::new();
    for t in &dds.snapshot.tasks {
        if !t.assigned_agent.is_empty() {
            *tasks_per_agent
                .entry(t.assigned_agent.as_str())
                .or_insert(0) += 1;
        }
    }

    for agent in &discovery.agents {
        seen_agents.insert(agent.agent_id.clone());
        let age = now.saturating_sub(agent.last_update_ns) / 1_000_000_000;
        let alive = age <= 30;
        let key = format!("agent:{}", agent.agent_id);
        let handled = tasks_per_agent
            .get(agent.agent_id.as_str())
            .copied()
            .unwrap_or(0);
        let edge_label = if handled > 0 {
            format!("HRW · {handled} task(s)")
        } else {
            String::from("Tasks / Registry")
        };
        right_specs.push((
            GraphNode {
                key: key.clone(),
                title: short_agent(&agent.agent_id),
                subtitle: format!(
                    "slots {}/{} · {:.0}ms",
                    agent.slots_busy, agent.slots_total, agent.ema_latency_ms
                ),
                badge: Some(String::from("AGENTE")),
                accent: if alive {
                    theme::PRIMARY_FIXED_DIM
                } else {
                    theme::STALE
                },
                alive,
                radius: 29.0,
                pos: center,
                is_hub: false,
            },
            GraphEdge {
                from: String::from("bus"),
                to: key,
                label: edge_label,
                color: if alive {
                    theme::PRIMARY_FIXED_DIM
                } else {
                    theme::STALE
                },
                dashed: false,
                bidirectional: true,
                curve_offset: -14.0,
            },
        ));
    }
    for row in &dds.snapshot.agents {
        if seen_agents.contains(&row.agent_id) {
            continue;
        }
        let key = format!("agent:{}", row.agent_id);
        right_specs.push((
            GraphNode {
                key: key.clone(),
                title: short_agent(&row.agent_id),
                subtitle: format!("slots {}/{}", row.slots_busy, row.slots_total),
                badge: Some(String::from("AGENTE")),
                accent: theme::PRIMARY_FIXED_DIM,
                alive: true,
                radius: 29.0,
                pos: center,
                is_hub: false,
            },
            GraphEdge {
                from: String::from("bus"),
                to: key,
                label: String::from("Tasks / Registry"),
                color: theme::PRIMARY_FIXED_DIM,
                dashed: false,
                bidirectional: true,
                curve_offset: -14.0,
            },
        ));
    }

    for server in discovery.servers.iter().take(3) {
        let key = format!("server:{}", server.server_id);
        right_specs.push((
            GraphNode {
                key: key.clone(),
                title: server.server_id.clone(),
                subtitle: format!(
                    "slots {}/{}",
                    server.slots_processing,
                    server.slots_idle + server.slots_processing
                ),
                badge: Some(String::from("LLM")),
                accent: if server.ready {
                    theme::WARN
                } else {
                    theme::STALE
                },
                alive: server.ready,
                radius: 27.0,
                pos: center,
                is_hub: false,
            },
            GraphEdge {
                from: String::from("bus"),
                to: key,
                label: String::from("ServerStatus"),
                color: theme::WARN,
                dashed: false,
                bidirectional: true,
                curve_offset: 14.0,
            },
        ));
    }

    let tool_count = dds.snapshot.tools.len();
    right_specs.push((
        GraphNode {
            key: String::from("tools"),
            title: String::from("MCP Gateway"),
            subtitle: format!("{tool_count} tool call(s)"),
            badge: Some(String::from("MCP")),
            accent: if tool_count > 0 {
                theme::OK
            } else {
                theme::OUTLINE
            },
            alive: tool_count > 0,
            radius: 25.0,
            pos: center,
            is_hub: false,
        },
        GraphEdge {
            from: String::from("bus"),
            to: String::from("tools"),
            label: format!("ToolCall ({tool_count})"),
            color: if tool_count > 0 {
                theme::OK
            } else {
                theme::OUTLINE
            },
            dashed: tool_count == 0,
            bidirectional: true,
            curve_offset: 12.0,
        },
    ));

    place_arc(&mut right_specs, center, rx, ry, -52.0, 52.0);
    for (n, e) in right_specs {
        nodes.push(n);
        edges.push(e);
    }

    (nodes, edges)
}

fn place_arc(
    items: &mut [(GraphNode, GraphEdge)],
    center: egui::Pos2,
    rx: f32,
    ry: f32,
    start_deg: f32,
    end_deg: f32,
) {
    let n = items.len();
    if n == 0 {
        return;
    }
    for (i, (node, _)) in items.iter_mut().enumerate() {
        let t = if n == 1 {
            0.5
        } else {
            i as f32 / (n - 1) as f32
        };
        let deg = start_deg + (end_deg - start_deg) * t;
        let rad = deg.to_radians();
        node.pos = egui::pos2(center.x + rx * rad.cos(), center.y + ry * rad.sin());
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_curved_edge(
    painter: &egui::Painter,
    p0: egui::Pos2,
    r0: f32,
    p1: egui::Pos2,
    r1: f32,
    edge: &GraphEdge,
    color: egui::Color32,
    width: f32,
    show_label: bool,
) {
    let delta = p1 - p0;
    let dist = delta.length();
    if dist < r0 + r1 + 4.0 {
        return;
    }
    let dir = delta / dist;
    let normal = egui::vec2(-dir.y, dir.x);
    let start = p0 + dir * (r0 + 3.0);
    let end = p1 - dir * (r1 + 4.0);
    let mid = egui::pos2((start.x + end.x) * 0.5, (start.y + end.y) * 0.5);
    let ctrl = mid + normal * edge.curve_offset;

    let steps = 20usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let inv = 1.0 - t;
        let x = inv * inv * start.x + 2.0 * inv * t * ctrl.x + t * t * end.x;
        let y = inv * inv * start.y + 2.0 * inv * t * ctrl.y + t * t * end.y;
        pts.push(egui::pos2(x, y));
    }

    let stroke = egui::Stroke::new(width, color);
    if edge.dashed {
        for pair in pts.chunks(2) {
            if pair.len() == 2 {
                painter.line_segment([pair[0], pair[1]], stroke);
            }
        }
    } else {
        painter.add(egui::Shape::line(pts.clone(), stroke));
    }

    // Seta na ponta destino
    if pts.len() >= 2 {
        let tip = pts[pts.len() - 1];
        let prev = pts[pts.len() - 2];
        draw_arrowhead(painter, prev, tip, color, 7.0);
        if edge.bidirectional {
            draw_arrowhead(painter, pts[1], pts[0], color, 6.0);
        }
    }

    // Etiqueta no meio da curva
    if show_label && !edge.label.is_empty() {
        let label_pos = pts[steps / 2];
        let galley = painter.layout_no_wrap(
            edge.label.clone(),
            egui::FontId::monospace(8.5),
            theme::ON_SURFACE,
        );
        let pad = egui::vec2(5.0, 2.0);
        let bg = egui::Rect::from_center_size(label_pos, galley.size() + pad * 2.0);
        painter.rect_filled(bg, egui::CornerRadius::same(4), theme::SURFACE_LOW);
        painter.rect_stroke(
            bg,
            egui::CornerRadius::same(4),
            egui::Stroke::new(0.8, theme::tint(color, 120)),
            egui::StrokeKind::Inside,
        );
        painter.galley(bg.min + pad, galley, theme::ON_SURFACE);
    }
}

fn draw_arrowhead(
    painter: &egui::Painter,
    from: egui::Pos2,
    tip: egui::Pos2,
    color: egui::Color32,
    size: f32,
) {
    let dir = (tip - from).normalized();
    let perp = egui::vec2(-dir.y, dir.x);
    let base = tip - dir * size;
    let p1 = base + perp * (size * 0.48);
    let p2 = base - perp * (size * 0.48);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, p1, p2],
        color,
        egui::Stroke::NONE,
    ));
}

fn draw_graph_node(painter: &egui::Painter, node: &GraphNode, selected: bool, hovered: bool) {
    // Halo sutil para hub central, selecionado ou hovered
    if node.is_hub || selected || hovered {
        let halo_r = node.radius + if selected { 7.0 } else { 5.0 };
        painter.circle_filled(
            node.pos,
            halo_r,
            theme::tint(node.accent, if selected { 45 } else { 24 }),
        );
    }

    // Corpo circular do nó
    painter.circle_filled(node.pos, node.radius, theme::SURFACE_CONTAINER);
    painter.circle_stroke(
        node.pos,
        node.radius,
        egui::Stroke::new(
            if selected || hovered {
                2.5
            } else if node.is_hub {
                2.2
            } else {
                1.6
            },
            if selected {
                theme::PRIMARY_CONTAINER
            } else {
                node.accent
            },
        ),
    );
    if node.is_hub {
        painter.circle_stroke(
            node.pos,
            node.radius - 5.0,
            egui::Stroke::new(1.0, theme::tint(node.accent, 90)),
        );
    }

    // Ponto de status
    let dot_pos = egui::pos2(node.pos.x, node.pos.y - node.radius + 9.0);
    painter.circle_filled(
        dot_pos,
        3.2,
        if node.alive {
            node.accent
        } else {
            theme::STALE
        },
    );

    // Badge de papel (topo do nó)
    if let Some(badge) = &node.badge {
        let b_galley = painter.layout_no_wrap(
            badge.clone(),
            egui::FontId::monospace(7.5),
            theme::ON_PRIMARY,
        );
        let pill_w = b_galley.size().x + 8.0;
        let pill = egui::Rect::from_center_size(
            egui::pos2(node.pos.x, node.pos.y - node.radius - 2.0),
            egui::vec2(pill_w, 13.0),
        );
        painter.rect_filled(pill, egui::CornerRadius::same(6), node.accent);
        painter.galley(
            egui::pos2(
                pill.center().x - b_galley.size().x * 0.5,
                pill.center().y - b_galley.size().y * 0.5,
            ),
            b_galley,
            theme::ON_PRIMARY,
        );
    }

    // Rótulo principal (dentro ou logo abaixo do nó)
    let title = fit_text(
        painter,
        &node.title,
        egui::FontId::monospace(if node.is_hub { 9.5 } else { 9.0 }),
        if node.is_hub { 82.0 } else { 112.0 },
    );
    if node.is_hub {
        painter.text(
            egui::pos2(node.pos.x, node.pos.y - 3.0),
            egui::Align2::CENTER_CENTER,
            title,
            egui::FontId::monospace(9.5),
            theme::ON_SURFACE,
        );
        painter.text(
            egui::pos2(node.pos.x, node.pos.y + 11.0),
            egui::Align2::CENTER_CENTER,
            fit_text(painter, &node.subtitle, egui::FontId::monospace(8.0), 80.0),
            egui::FontId::monospace(8.0),
            theme::ON_SURFACE_VARIANT,
        );
    } else {
        // Abreviação central dentro do círculo + nome/subtítulo nítidos abaixo
        let glyph = node
            .title
            .chars()
            .take(5)
            .collect::<String>()
            .to_ascii_uppercase();
        painter.text(
            egui::pos2(node.pos.x, node.pos.y + 2.0),
            egui::Align2::CENTER_CENTER,
            glyph,
            egui::FontId::monospace(9.5),
            theme::ON_SURFACE,
        );
        let label_y = node.pos.y + node.radius + 5.0;
        painter.text(
            egui::pos2(node.pos.x, label_y),
            egui::Align2::CENTER_TOP,
            title,
            egui::FontId::monospace(9.0),
            theme::ON_SURFACE,
        );
        painter.text(
            egui::pos2(node.pos.x, label_y + 12.0),
            egui::Align2::CENTER_TOP,
            fit_text(painter, &node.subtitle, egui::FontId::monospace(8.0), 124.0),
            egui::FontId::monospace(8.0),
            theme::ON_SURFACE_VARIANT,
        );
    }
}
