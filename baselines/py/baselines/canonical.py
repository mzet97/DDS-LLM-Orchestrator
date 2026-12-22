"""Representação canônica de workflow, independente de framework (REQ-PARITY-001).

A mesma condição experimental é descrita UMA vez e projetada para os três
braços (DDS, MAF, LangGraph). O hash é sha256 da serialização canônica (chaves
ordenadas, sem campos voláteis) e serve de base para o teste diferencial.

Nada aqui executa inferência: é contrato e validação.
"""

from __future__ import annotations

import hashlib
import json
from dataclasses import dataclass, field
from pathlib import Path

SCHEMA = "canonical-workflow.v1"

PROMPTS_DIR = Path(__file__).parent / "prompts"


@dataclass(frozen=True)
class CanonicalNode:
    node_id: str
    depends_on: tuple[str, ...] = ()
    agent_logical_id: str = ""
    prompt_system: str = ""
    prompt_user_template: str = ""
    model_requested: str = ""
    model_resolved: str = ""
    max_output_tokens: int = 0
    temperature: float = 0.0
    top_p: float = 1.0
    stream: bool = True
    reasoning: str = "none"
    timeout_s: float = 0.0
    max_retries: int = 0
    tools: tuple[str, ...] = ()
    inputs: tuple[str, ...] = ()
    outputs: tuple[str, ...] = ()

    def to_dict(self) -> dict:
        return {
            "node_id": self.node_id,
            "depends_on": list(self.depends_on),
            "agent_logical_id": self.agent_logical_id,
            "prompt_system": self.prompt_system,
            "prompt_user_template": self.prompt_user_template,
            "model_requested": self.model_requested,
            "model_resolved": self.model_resolved,
            "max_output_tokens": self.max_output_tokens,
            "temperature": self.temperature,
            "top_p": self.top_p,
            "stream": self.stream,
            "reasoning": self.reasoning,
            "timeout_s": self.timeout_s,
            "max_retries": self.max_retries,
            "tools": list(self.tools),
            "inputs": list(self.inputs),
            "outputs": list(self.outputs),
        }


@dataclass(frozen=True)
class CanonicalWorkflow:
    workflow_id: str
    benchmark_case_id: str
    nodes: tuple[CanonicalNode, ...]
    completion_criteria: tuple[str, ...] = ("all_nodes_done",)
    allowed_resources: tuple[str, ...] = ()

    def to_dict(self) -> dict:
        return {
            "schema": SCHEMA,
            "workflow_id": self.workflow_id,
            "benchmark_case_id": self.benchmark_case_id,
            "dag": [n.to_dict() for n in self.nodes],
            "completion_criteria": list(self.completion_criteria),
            "allowed_resources": list(self.allowed_resources),
        }

    def canonical_json(self) -> str:
        return json.dumps(self.to_dict(), sort_keys=True, separators=(",", ":"), ensure_ascii=False)

    def hash(self) -> str:
        return hashlib.sha256(self.canonical_json().encode("utf-8")).hexdigest()

    def node_hashes(self) -> dict[str, str]:
        out: dict[str, str] = {}
        for node in self.nodes:
            payload = json.dumps(node.to_dict(), sort_keys=True, separators=(",", ":"), ensure_ascii=False)
            out[node.node_id] = hashlib.sha256(payload.encode("utf-8")).hexdigest()
        return out


def validate(workflow: CanonicalWorkflow) -> list[str]:
    """Devolve a lista de problemas (vazia = válido). Nunca corrige em silêncio."""
    problems: list[str] = []
    ids = [n.node_id for n in workflow.nodes]
    if len(set(ids)) != len(ids):
        problems.append("node_id duplicado")
    known = set(ids)
    for node in workflow.nodes:
        for dep in node.depends_on:
            if dep not in known:
                problems.append(f"{node.node_id}: dependencia inexistente {dep}")
        if not node.model_resolved:
            problems.append(f"{node.node_id}: modelo resolvido ausente")
        if node.max_output_tokens <= 0:
            problems.append(f"{node.node_id}: max_output_tokens invalido")
        if not node.outputs:
            problems.append(f"{node.node_id}: nenhuma saida declarada")

    # ciclo por DFS com cores
    color: dict[str, int] = {}
    deps = {n.node_id: n.depends_on for n in workflow.nodes}

    def visit(node_id: str) -> None:
        state = color.get(node_id, 0)
        if state == 1:
            problems.append(f"ciclo envolvendo {node_id}")
            return
        if state == 2:
            return
        color[node_id] = 1
        for dep in deps.get(node_id, ()):
            if dep in deps:
                visit(dep)
        color[node_id] = 2

    for node_id in ids:
        visit(node_id)
    return problems


def compare_projections(arms: dict[str, CanonicalWorkflow]) -> list[str]:
    """Diferencial entre braços: qualquer divergência de DAG, prompt, modelo ou
    parâmetro aparece aqui. Não normaliza conteúdo semântico."""
    problems: list[str] = []
    if not arms:
        return ["nenhum braço informado"]
    reference_name, reference = next(iter(arms.items()))
    ref_hash = reference.hash()
    ref_nodes = reference.node_hashes()
    for name, workflow in arms.items():
        if name == reference_name:
            continue
        if workflow.hash() != ref_hash:
            problems.append(f"{name}: hash canonico difere de {reference_name}")
        node_hashes = workflow.node_hashes()
        for node_id, digest in ref_nodes.items():
            if node_id not in node_hashes:
                problems.append(f"{name}: no ausente {node_id}")
            elif node_hashes[node_id] != digest:
                problems.append(f"{name}: no {node_id} diverge de {reference_name}")
    return problems


def from_prompt_files(
    workflow_id: str,
    case_id: str,
    steps: list[tuple[str, str, tuple[str, ...]]],
    model_requested: str,
    model_resolved: str,
    max_output_tokens: int,
    temperature: float = 0.0,
    top_p: float = 1.0,
    stream: bool = True,
    reasoning: str = "none",
    timeout_s: float = 180.0,
    max_retries: int = 0,
) -> CanonicalWorkflow:
    """Constrói o canônico a partir dos prompts versionados do projeto.

    `steps`: [(node_id, arquivo_de_prompt, depends_on), ...]
    """
    nodes = []
    for node_id, filename, depends_on in steps:
        path = PROMPTS_DIR / filename
        template = path.read_text(encoding="utf-8")
        nodes.append(
            CanonicalNode(
                node_id=node_id,
                depends_on=tuple(depends_on),
                agent_logical_id=node_id,
                prompt_user_template=template,
                model_requested=model_requested,
                model_resolved=model_resolved,
                max_output_tokens=max_output_tokens,
                temperature=temperature,
                top_p=top_p,
                stream=stream,
                reasoning=reasoning,
                timeout_s=timeout_s,
                max_retries=max_retries,
                inputs=("intent",),
                outputs=(f"{node_id}_out",),
            )
        )
    return CanonicalWorkflow(workflow_id=workflow_id, benchmark_case_id=case_id, nodes=tuple(nodes))


SEQ_STEPS = [
    ("A", "seq_A_analyst_v1.txt", ()),
    ("B", "seq_B_reviewer_v1.txt", ("A",)),
    ("C", "seq_C_consolidator_v1.txt", ("B",)),
]
