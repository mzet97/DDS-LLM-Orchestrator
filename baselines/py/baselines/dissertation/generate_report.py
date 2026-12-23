"""Gerador consolidado de relatório Markdown + tabelas LaTeX da campanha (Cap. 5 + Cap. 6)."""

from __future__ import annotations

import argparse
import json
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

from baselines.dissertation.stats import format_latex_table, format_markdown_table


def generate_report(campaign_dir: Path, out_md: Path, out_tex_dir: Path | None = None) -> None:
    idx_path = campaign_dir / "campaign_index.json"
    if idx_path.is_file():
        data: dict[str, Any] = json.loads(idx_path.read_text(encoding="utf-8"))
    else:
        data = {}
        for sub in sorted(campaign_dir.iterdir()):
            sp = sub / "summary.json"
            if sp.is_file():
                data[sub.name.upper()] = json.loads(sp.read_text(encoding="utf-8"))

    lines = [
        "# Relatório Consolidado — Campanha Experimental da Dissertação (Fase 915)",
        "",
        f"- **Gerado em (UTC):** {datetime.now(timezone.utc).isoformat()}",
        f"- **Diretório fonte:** `{campaign_dir}`",
        f"- **Experimentos presentes:** {', '.join(sorted(data.keys()))}",
        "",
        "## Resumo Executivo por Experimento",
        "",
    ]

    rows = []
    for exp_id in sorted(data.keys()):
        d = data[exp_id]
        mode = d.get("mode", "?")
        status = "PASS"
        detail = ""
        if exp_id == "EXT0":
            status = "PASS" if d.get("pass") else "FAIL"
            detail = f"{d.get('byte_identical')}/{d.get('comparisons')} byte-idênticos"
        elif exp_id == "EXT1":
            status = "PASS" if d.get("closure_under_5pct") else "WARN"
            detail = f"erro fechamento={d.get('max_parcel_closure_error_pct', 0):.2f}%"
        elif exp_id == "EXT3":
            tp = d.get("h2_tost_throughput_15pct", {})
            detail = f"H2 vazão c={d.get('target_c_h2')}: {tp.get('verdict', '?')}"
        elif exp_id == "EXT4":
            h3 = d.get("h3_tost_logical_stage_c", {})
            detail = f"H3 falha lógica: {h3.get('verdict', '?')}; dup={d.get('duplicates', 0)}"
        elif exp_id == "EXT-C":
            detail = f"k={list(d.get('by_k', {}).keys())}"
        elif exp_id == "EXP5":
            detail = f"step1={len(d.get('step1_isolated', {}))} pols; step2={len(d.get('step2_profiles', {}))} perfis"
        elif exp_id == "EXP6":
            detail = f"A={d.get('part_a_valid_refs')}/100; B={d.get('part_b_status')}"
        elif exp_id == "EXP7":
            status = "PASS" if d.get("scenarios_passed") == d.get("scenarios_total") else "FAIL"
            detail = f"{d.get('scenarios_passed')}/{d.get('scenarios_total')} cenários"
        elif exp_id == "EXP8":
            detail = f"escalas={list(d.get('agent_scaling', {}).keys())} agentes"
        elif exp_id == "EXP9":
            status = "PASS" if d.get("total_improper_permits") == 0 else "FAIL"
            detail = f"{d.get('scenarios_passed')}/{d.get('scenarios_total')} cenários; indevidas={d.get('total_improper_permits')}"
        elif exp_id == "EXP10":
            status = "PASS" if d.get("scenarios_passed") == d.get("scenarios_total") else "FAIL"
            detail = f"{d.get('scenarios_passed')}/{d.get('scenarios_total')} cenários; live={d.get('live_openrouter_status')}"
        elif exp_id == "EXP11":
            status = "PASS" if d.get("writes_outside_root_total") == 0 else "FAIL"
            detail = f"{d.get('scenarios_passed')}/{d.get('scenarios_total')} cenários; fora_raiz={d.get('writes_outside_root_total')}"
        elif exp_id == "EXP12":
            status = "PASS" if d.get("all_under_2s_sla") else "FAIL"
            detail = f"{d.get('executions_completed')}/{d.get('executions_planned')} execs; SLA<2s={d.get('all_under_2s_sla')}"
        elif exp_id == "EXP13":
            status = "PASS" if d.get("all_p1_p8_passed") else "FAIL"
            detail = f"P1–P8: {d.get('runs_passed_p1_p8')}/{d.get('runs_total')} runs"
        else:
            detail = str(d.get("status", ""))
        rows.append([exp_id, mode, status, detail])

    lines.append(format_markdown_table(["Experimento", "Modo", "Status", "Resumo"], rows))
    out_md.parent.mkdir(parents=True, exist_ok=True)
    out_md.write_text("\n".join(lines), encoding="utf-8")

    if out_tex_dir is not None:
        out_tex_dir.mkdir(parents=True, exist_ok=True)
        tex = format_latex_table(
            ["Experimento", "Modo", "Status", "Resumo"],
            rows,
            "Resumo da campanha experimental da Fase 915.",
            "tab:campanha-915",
        )
        (out_tex_dir / "tab_campanha_915.tex").write_text(tex, encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="baselines.dissertation.generate_report")
    p.add_argument("--campaign-dir", required=True, type=Path)
    p.add_argument("--out-md", required=True, type=Path)
    p.add_argument("--out-tex-dir", type=Path, default=None)
    args = p.parse_args(argv)
    generate_report(args.campaign_dir, args.out_md, args.out_tex_dir)
    print(f"Relatório gerado em {args.out_md}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
