"""Carga REAL da campanha: casos reais, prompts de papel e materializacao do
sandbox de arquivos + do --tools-file do agente Rust.

Estes testes NAO rodam inferencia. Eles validam a CARGA:

- fixtures/cases_real.jsonl: 6 enunciados de problema real (nao a frase
  sintetica de uma linha), com artefatos citaveis e sinalizacao de banco;
- prompts/real/: prompts de papel (especialista, corretude,
  seguranca/dados, revisor critico, relator) com PROMPT_VERSION:, SYSTEM: e
  RULES:, que instruem o uso efetivo das tools MCP;
- tools/make_sandbox.py: a raiz de sandbox que materializa os artefatos
  citados, com manifesto e sem segredos;
- tools/make_tools_file.py: o --tools-file do agente (nome MCP com
  sublinhado -> nome de barramento com ponto no PRIMEIRO sublinhado).

Rodar: cd src/rust/baselines/py && python -m pytest tests/test_real_workload.py -v
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

import pytest

from baselines.tools import make_sandbox, make_tools_file

PY_ROOT = Path(__file__).resolve().parents[1]
PKG_ROOT = PY_ROOT / "baselines"
REPO_ROOT = PY_ROOT.parents[1]
CASES_REAL = PKG_ROOT / "fixtures" / "cases_real.jsonl"
PROMPTS_REAL = PKG_ROOT / "prompts" / "real"
MANIFEST_NAME = ".sandbox-manifest.json"

# Papel -> arquivo de prompt. O cenario em paralelo (fork) usa DOIS
# especialistas: um de corretude e um de seguranca/dados.
ROLE_PROMPTS = {
    "analista_especialista_v1.txt": "analise",
    "especialista_corretude_v1.txt": "corretude",
    "especialista_seguranca_dados_v1.txt": "seguranca",
    "revisor_critico_v1.txt": "revisao",
    "relator_v1.txt": "relator",
}

# Catalogo de tools do servidor MCP dos baselines (nomes MCP, com sublinhado).
MCP_TOOLS = {
    "filesystem_read_file",
    "filesystem_list_directory",
    "filesystem_search_text",
    "database_list_tables",
    "database_describe_table",
    "database_query",
    "redis_get",
    "redis_scan",
    "redis_type",
    "redis_info",
}


def _cases() -> list[dict]:
    text = CASES_REAL.read_text(encoding="utf-8")
    return [json.loads(line) for line in text.splitlines() if line.strip()]


# ---------------------------------------------------------------- casos ----

def test_cases_real_file_has_six_well_formed_cases():
    cases = _cases()
    assert len(cases) == 6, f"esperados 6 casos reais, vieram {len(cases)}"
    ids = [c["id"] for c in cases]
    assert len(set(ids)) == 6, f"ids duplicados: {ids}"
    for case in cases:
        assert set(case) == {"id", "entry", "artifacts", "needs_db"}, case["id"]
        assert isinstance(case["id"], str) and case["id"].strip()
        assert isinstance(case["entry"], str) and case["entry"].strip()
        assert isinstance(case["artifacts"], list)
        assert isinstance(case["needs_db"], bool)


def test_entries_are_real_task_statements_not_one_liners():
    """A carga sintetica era uma frase por caso; a real e um enunciado."""
    for case in _cases():
        entry = case["entry"]
        assert len(entry) > 300, f"{case['id']}: enunciado curto demais"
        assert entry.count(".") >= 4, f"{case['id']}: enunciado raso demais"
        # o formato de evidencia da campanha e a citacao arquivo:linha
        assert re.search(r"cite|citad|registre|evid.ncia|arquivo:linha",
                        entry, re.I), (
            f"{case['id']}: enunciado nao pede evidencia citavel")


def test_db_cases_do_not_presuppose_the_schema():
    """O caso de banco diz O QUE perguntar, sem nomear tabela/coluna."""
    for case in _cases():
        if not case["needs_db"]:
            continue
        entry = case["entry"]
        assert not re.search(r"\bSELECT\b", entry, re.I), case["id"]
        assert not re.search(r"\bFROM\s+\w", entry, re.I), case["id"]


def test_two_cases_are_data_cases_answered_only_with_database_tools():
    cases = _cases()
    db_cases = [c for c in cases if c["needs_db"]]
    assert len(db_cases) == 2, [c["id"] for c in db_cases]
    for case in db_cases:
        assert case["artifacts"] == [], case["id"]
    for case in cases:
        if not case["needs_db"]:
            assert case["artifacts"], case["id"]


def test_case_artifacts_exist_in_the_repo_and_are_relative():
    for case in _cases():
        for rel in case["artifacts"]:
            path = Path(rel)
            assert not path.is_absolute(), rel
            assert ".." not in path.parts, rel
            assert (REPO_ROOT / rel).is_file(), f"{case['id']}: {rel} nao existe"


def test_case_ids_are_stable_and_ordered():
    ids = [c["id"] for c in _cases()]
    assert ids == [f"real-{i:02d}" for i in range(1, 7)], ids


# -------------------------------------------------------------- prompts ----

def test_real_prompts_exist_one_file_per_role():
    for filename in ROLE_PROMPTS:
        assert (PROMPTS_REAL / filename).is_file(), filename


def test_real_prompts_have_the_required_fields():
    for filename in ROLE_PROMPTS:
        text = (PROMPTS_REAL / filename).read_text(encoding="utf-8")
        assert "PROMPT_VERSION:" in text, filename
        assert "SYSTEM:" in text, filename
        assert "RULES:" in text, filename
        version = re.search(r"PROMPT_VERSION:\s*(\S+)", text)
        assert version and version.group(1).strip(), filename


def test_real_prompts_are_specialist_prompts_not_three_line_stubs():
    for filename in ROLE_PROMPTS:
        text = (PROMPTS_REAL / filename).read_text(encoding="utf-8")
        assert len(text.splitlines()) >= 20, f"{filename}: prompt raso"
        assert len(text) > 800, f"{filename}: prompt curto demais"


def test_real_prompts_have_distinct_versions():
    versions = []
    for filename in ROLE_PROMPTS:
        text = (PROMPTS_REAL / filename).read_text(encoding="utf-8")
        versions.append(re.search(r"PROMPT_VERSION:\s*(\S+)", text).group(1))
    assert len(set(versions)) == len(versions), versions


def test_real_prompts_instruct_effective_use_of_the_mcp_tools():
    """Cada papel tem de citar tools concretas do servidor MCP."""
    cited_total: set[str] = set()
    for filename in ROLE_PROMPTS:
        text = (PROMPTS_REAL / filename).read_text(encoding="utf-8")
        cited = {t for t in MCP_TOOLS if t in text}
        assert len(cited) >= 2, f"{filename}: cita {sorted(cited)}"
        cited_total |= cited
    # o conjunto de prompts cobre filesystem E banco/redis.
    assert "filesystem_read_file" in cited_total
    assert "filesystem_search_text" in cited_total
    assert cited_total & {"database_query", "database_list_tables"}, cited_total
    assert cited_total & {"redis_scan", "redis_type", "redis_info"}, cited_total


# -------------------------------------------------------------- sandbox ----

def test_sandbox_copies_exactly_what_the_manifest_declares(tmp_path):
    sandbox = tmp_path / "sandbox"
    report = make_sandbox.build_sandbox(
        cases_path=CASES_REAL, repo_root=REPO_ROOT, sandbox_root=sandbox)
    manifest = json.loads(
        (sandbox / MANIFEST_NAME).read_text(encoding="utf-8"))
    declared = {entry["path"] for entry in manifest["files"]}
    on_disk = {
        p.relative_to(sandbox).as_posix()
        for p in sandbox.rglob("*")
        if p.is_file() and p.name != MANIFEST_NAME
    }
    assert declared, "sandbox vazio"
    assert declared == on_disk, (
        f"saiu do manifesto: {sorted(on_disk - declared)}; "
        f"no manifesto e sem arquivo: {sorted(declared - on_disk)}")
    assert set(report.copied_paths) == declared
    assert report.copied == len(declared)


def test_sandbox_manifest_records_origin_and_hash(tmp_path):
    sandbox = tmp_path / "sandbox"
    make_sandbox.build_sandbox(
        cases_path=CASES_REAL, repo_root=REPO_ROOT, sandbox_root=sandbox)
    manifest = json.loads(
        (sandbox / MANIFEST_NAME).read_text(encoding="utf-8"))
    assert manifest["files"]
    for entry in manifest["files"]:
        assert set(entry) >= {"path", "bytes", "sha256"}
        assert entry["bytes"] > 0
        assert len(entry["sha256"]) == 64
    assert "created_utc" in manifest
    assert "cases" in manifest


def test_sandbox_never_copies_secrets(tmp_path):
    repo = tmp_path / "repo"
    (repo / "sub").mkdir(parents=True)
    (repo / ".env").write_text("OPENROUTER_API_KEY=nao-copiar", encoding="utf-8")
    (repo / "sub" / "ok.txt").write_text("ok", encoding="utf-8")
    (repo / "sub" / "id_rsa").write_text("PRIVATE KEY", encoding="utf-8")
    (repo / "target").mkdir()
    (repo / "target" / "build.bin").write_text("bin", encoding="utf-8")
    cases = tmp_path / "cases.jsonl"
    cases.write_text(json.dumps({
        "id": "x", "entry": "e", "needs_db": False,
        "artifacts": [".env", "sub/ok.txt", "sub/id_rsa", "target/build.bin"],
    }) + "\n", encoding="utf-8")

    sandbox = tmp_path / "sb"
    report = make_sandbox.build_sandbox(
        cases_path=cases, repo_root=repo, sandbox_root=sandbox)

    assert "sub/ok.txt" in report.copied_paths
    for secret in (".env", "sub/id_rsa", "target/build.bin"):
        assert secret not in report.copied_paths, secret
        assert not (sandbox / secret).exists(), secret
    assert len(report.skipped) == 3, report.skipped
    skipped = {s["path"] for s in report.skipped}
    assert skipped == {".env", "sub/id_rsa", "target/build.bin"}


def test_sandbox_refuses_paths_outside_the_repo(tmp_path):
    repo = tmp_path / "repo"
    repo.mkdir()
    (repo / "ok.txt").write_text("ok", encoding="utf-8")
    cases = tmp_path / "cases.jsonl"
    cases.write_text(json.dumps({
        "id": "x", "entry": "e", "needs_db": False,
        "artifacts": ["ok.txt", "../fora.txt", "/abs.txt"],
    }) + "\n", encoding="utf-8")
    sandbox = tmp_path / "sb"
    report = make_sandbox.build_sandbox(
        cases_path=cases, repo_root=repo, sandbox_root=sandbox)
    assert report.copied_paths == ["ok.txt"]
    assert len(report.skipped) == 2, report.skipped


# ----------------------------------------------------------- tools-file ----

# tools/list fixo (mesmo formato do protocolo MCP) para testar a regra de
# nomes sem depender de servidor.
TOOLS_LIST_FIXTURE = {
    "tools": [
        {"name": "filesystem_read_file", "description": "le um arquivo",
         "inputSchema": {"type": "object",
                         "properties": {"path": {"type": "string"}}}},
        {"name": "filesystem_list_directory", "description": "lista",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "database_query", "description": "consulta somente leitura",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "redis_scan", "description": "lista chaves",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "a_b_c", "description": "tres segmentos",
         "inputSchema": {"type": "object", "properties": {}}},
    ]
}


def test_tools_file_applies_the_first_underscore_to_dot_rule():
    specs = make_tools_file.build_tool_specs(TOOLS_LIST_FIXTURE)
    bus = {s["name"]: s["bus_name"] for s in specs}
    assert bus["filesystem_read_file"] == "filesystem.read_file"
    assert bus["filesystem_list_directory"] == "filesystem.list_directory"
    assert bus["database_query"] == "database.query"
    assert bus["redis_scan"] == "redis.scan"
    # SO o primeiro sublinhado vira ponto.
    assert bus["a_b_c"] == "a.b_c"


def test_tool_specs_carry_the_fields_the_rust_agent_requires():
    specs = make_tools_file.build_tool_specs(TOOLS_LIST_FIXTURE)
    assert len(specs) == len(TOOLS_LIST_FIXTURE["tools"])
    for spec in specs:
        assert set(spec) == {"name", "bus_name", "description", "parameters"}
        assert spec["name"]
        assert spec["bus_name"]
        assert isinstance(spec["parameters"], dict)
        assert spec["parameters"].get("type") == "object"


def test_tools_file_keeps_the_input_schema_of_the_server():
    specs = make_tools_file.build_tool_specs(TOOLS_LIST_FIXTURE)
    by_name = {s["name"]: s for s in specs}
    assert by_name["filesystem_read_file"]["parameters"]["properties"] == {
        "path": {"type": "string"}}
    assert by_name["filesystem_read_file"]["description"] == "le um arquivo"


RUST_TOOL_SPEC = REPO_ROOT / "crates" / "agent" / "src" / "tool_loop.rs"


def _rust_tool_spec_fields() -> set[str]:
    """Campos declarados pelo struct ToolSpec do agente Rust."""
    text = RUST_TOOL_SPEC.read_text(encoding="utf-8")
    block = re.search(r"pub struct ToolSpec \{(.*?)\n\}", text, re.S)
    assert block, "ToolSpec nao encontrado em tool_loop.rs"
    return set(re.findall(r"pub (\w+):", block.group(1)))


def test_generated_spec_keys_match_the_rust_tool_spec_struct():
    """O --tools-file gerado tem que casar com o struct ToolSpec do agente
    Rust (crates/agent/src/tool_loop.rs): se o struct mudar, este teste
    quebra."""
    fields = _rust_tool_spec_fields()
    assert fields == {"name", "bus_name", "description", "parameters"}
    for spec in make_tools_file.build_tool_specs(TOOLS_LIST_FIXTURE):
        assert set(spec) <= fields, spec


def test_tools_file_is_written_as_a_json_array():
    specs = make_tools_file.build_tool_specs(TOOLS_LIST_FIXTURE)
    text = json.dumps(specs, ensure_ascii=False, indent=2)
    assert isinstance(json.loads(text), list)


def test_tools_file_from_a_real_mcp_server(tmp_path):
    """Round-trip de verdade: sobe o servidor MCP dos baselines e escreve o
    --tools-file do agente Rust."""
    pytest.importorskip("mcp")
    root = tmp_path / "root"
    root.mkdir()
    (root / "a.txt").write_text("oi", encoding="utf-8")
    out = tmp_path / "tools.json"

    code = make_tools_file.write_tools_file(
        command=[sys.executable, "-m", "baselines.mcp.server", "--root", str(root)],
        output=out,
        cwd=str(PY_ROOT),
    )
    assert code == 0
    data = json.loads(out.read_text(encoding="utf-8"))
    assert isinstance(data, list) and data
    names = {d["name"] for d in data}
    assert "filesystem_read_file" in names
    bus = {d["name"]: d["bus_name"] for d in data}
    assert bus["filesystem_read_file"] == "filesystem.read_file"
    for spec in data:
        assert set(spec) == {"name", "bus_name", "description", "parameters"}


def test_split_command_keeps_native_paths_intact(tmp_path):
    """No Windows o backslash e separador de caminho: o split nao pode
    comer o "C:\\dir" do caminho do servidor."""
    root = tmp_path / "root"
    parts = make_tools_file.split_command(
        f"{sys.executable} -m baselines.mcp.server --root {root}")
    assert parts[0] == sys.executable
    assert parts[1:4] == ["-m", "baselines.mcp.server", "--root"]
    assert parts[4] == str(root)


def test_make_sandbox_cli_materializes_the_sandbox(tmp_path):
    out = tmp_path / "sandbox"
    code = make_sandbox.main([
        "--cases", str(CASES_REAL),
        "--repo-root", str(REPO_ROOT),
        "--out", str(out),
    ])
    assert code == 0
    manifest = json.loads((out / MANIFEST_NAME).read_text(encoding="utf-8"))
    assert manifest["files"]
    assert (out / "deny.toml").is_file()
    assert (out / ".cargo" / "audit.toml").is_file()
    assert (out / "crates" / "agent" / "src" / "claim.rs").is_file()
    assert not [p for p in out.rglob("*") if p.name == ".env"]


def test_make_tools_file_cli_writes_the_agent_tools_file(tmp_path):
    pytest.importorskip("mcp")
    root = tmp_path / "root"
    root.mkdir()
    (root / "a.txt").write_text("oi", encoding="utf-8")
    out = tmp_path / "tools.json"
    code = make_tools_file.main([
        "--server", f"{sys.executable} -m baselines.mcp.server --root {root}",
        "--out", str(out),
        "--cwd", str(PY_ROOT),
    ])
    assert code == 0
    data = json.loads(out.read_text(encoding="utf-8"))
    names = {d["name"] for d in data}
    assert names >= {"filesystem_read_file", "filesystem_list_directory",
                     "filesystem_search_text"}
    bus = {d["name"]: d["bus_name"] for d in data}
    assert bus["filesystem_read_file"] == "filesystem.read_file"
