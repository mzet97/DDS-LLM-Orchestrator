"""Perguntas versionadas do Laya (T-900-M2-02).

O conjunto de perguntas, rótulos, idiomas e thresholds é VERSIONADO
(contracts.md: "Perguntas, rótulos, idiomas, ordem de opções, thresholds,
política e checkpoint são versionados"). Um resultado sem revisão é inválido.

Os rótulos dos `choice`/`score` seguem EXATAMENTE os literais do contrato
`WorkflowPlanning.idl` (emenda de prefixos M1-01) — o parser recusa rótulo
fora do conjunto.
"""

from typing import Any
import hashlib
import json

QUESTIONS_REVISION = 1
QUESTIONS_REVISION_V2 = 2
SUPPORTED_QUESTIONS_REVISIONS: tuple[int, ...] = (QUESTIONS_REVISION, QUESTIONS_REVISION_V2)

QOS_PROFILES = ["QI_BALANCED", "QI_CRITICAL", "QI_STREAM_LIKE", "QI_LOW_COST", "QI_FAILOVER"]

CAPABILITY_CATALOG_REVISION = 1
CAPABILITY_CATALOG = [
    "rust_refactor",
    "python_refactor",
    "unit_testing",
    "security_audit",
    "code_review",
    "research",
    "summarization",
    "translation",
]

COMPLEXITY_LEVELS = ["simple", "moderate", "complex", "very_complex"]
URGENCY_LEVELS = ["low", "normal", "high"]

# Revisão 2 (pós-V4 / POLICY_V7): rótulos operacionais sem ambiguidade,
# mantendo exatamente os mesmos índices 0..3 (complexity) e 0..2 (urgency).
COMPLEXITY_LEVELS_V2 = [
    "0: trivial atomic task",
    "1: bounded routine work with obvious steps (even a multi-item trivial checklist)",
    "2: real design trade-offs, cross-system dependencies, race conditions, data-integrity risk, or deep debugging",
    "3: multi-phase architectural/migration project requiring validation gates and rollback plan",
]
URGENCY_LEVELS_V2 = [
    "0: no real deadline (rhetorical speed words like 'quick'/'asap if convenient' = 0)",
    "1: concrete intermediate deadline for this request (days, this week, sprint, scheduled event)",
    "2: active live incident, production down, or users blocked right now (minutes matter)",
]

CAPABILITY_INSTRUCTIONS_V2: dict[str, str] = {
    "rust_refactor": (
        "Does this request require restructuring EXISTING Rust code (splitting modules, "
        "lifetimes, traits, removing unsafe)? Writing brand-new Rust code from scratch = No."
    ),
    "python_refactor": (
        "Does this request require restructuring EXISTING Python code (legacy cleanup, "
        "typing migration, splitting monolith)? Writing brand-new Python features from scratch = No."
    ),
    "unit_testing": (
        "Does this request require writing automated unit or regression tests for EXISTING code? "
        "Merely discussing or explaining testing strategy = No."
    ),
    "security_audit": (
        "Does this request require reviewing EXISTING code, config, or architecture for "
        "security vulnerabilities, authz flaws, compliance, or safety? "
        "Quality review without security focus = No."
    ),
    "code_review": (
        "Does this request require reviewing EXISTING code or a PR for readability, "
        "maintainability, design coherence, or non-security bugs? "
        "Pure security audits belong to security_audit."
    ),
    "research": (
        "Does this request require investigating options, surveying sources or state-of-the-art, "
        "or comparing evidence to produce a recommendation?"
    ),
    "summarization": (
        "Does this request require condensing an EXISTING long document, log, thread, "
        "or report into a summary or executive digest?"
    ),
    "translation": (
        "Does this request require translating EXISTING text or documentation from one "
        "human language to another?"
    ),
}

# Perguntas no formato `laya` (choice/noul/score). A ordem das opções é parte
# da revisão (contracts.md) — não reordenar sem nova revisão.
QUESTIONS_V1: dict[str, Any] = {
    "qos_profile": {
        "type": "choice",
        "instructions": "Which QoS objective best fits this workload?",
        "criteria": {
            "QI_BALANCED": "balanced latency and resource use",
            "QI_CRITICAL": "deadline and reliability-sensitive work",
            "QI_STREAM_LIKE": "interactive incremental streaming",
            "QI_LOW_COST": "resource-efficient batch work",
            "QI_FAILOVER": "resilience when execution resources are unavailable",
        },
    },
    "needs_planning": {
        "type": "noul",
        "instructions": "Does the request require multiple dependent tasks?",
    },
    "capabilities": {
        "type": "noul",
        "instructions": "Which capabilities does this request require? One independent question per capability.",
        "items": CAPABILITY_CATALOG,
    },
    "complexity": {
        "type": "score",
        "instructions": "How complex is the task?",
        "criteria": COMPLEXITY_LEVELS,
    },
    "urgency": {
        "type": "score",
        "instructions": "How urgent is the task?",
        "criteria": URGENCY_LEVELS,
    },
}

# Revisão 2 alinhada à rubrica unificada POLICY_V7 (sem alterar QUESTIONS_V1).
QUESTIONS_V2: dict[str, Any] = {
    "qos_profile": {
        "type": "choice",
        "instructions": (
            "Which QoS objective best fits this workload based ONLY on explicit evidence in the request?"
        ),
        "criteria": {
            "QI_BALANCED": (
                "routine one-shot deliverable with balanced latency and resource use; "
                "deadlines without concrete outage, SLA, financial, or safety harm belong here"
            ),
            "QI_CRITICAL": (
                "explicit concrete failure consequence (production outage, SLA breach, "
                "revenue or data loss, regulatory fine, safety risk); rhetorical emergency words alone do NOT qualify"
            ),
            "QI_STREAM_LIKE": (
                "user explicitly asks to receive usable partial outputs incrementally as each piece completes; "
                "progress bars or internal parallelism with one final deliverable do NOT qualify"
            ),
            "QI_LOW_COST": (
                "explicit priority on cheapest tier, idle/off-peak capacity, "
                "or budget-capped batch execution over speed"
            ),
            "QI_FAILOVER": (
                "explicit continuity requirement through provider or node outages "
                "(fallback route, retries with backoff, degraded-mode survival)"
            ),
        },
    },
    "needs_planning": {
        "type": "noul",
        "instructions": (
            "Does the request require multiple DEPENDENT subtasks where one output feeds the next "
            "or ordered artifacts must be produced sequentially? "
            "Enumerations of independent items or one single long task = No."
        ),
    },
    "capabilities": {
        "type": "noul",
        "instructions": (
            "Which capabilities does this request explicitly require operationally? "
            "Ignore mere mentions, essays, or already completed tasks. One independent question per capability."
        ),
        "items": CAPABILITY_CATALOG,
    },
    "complexity": {
        "type": "score",
        "instructions": (
            "Judge technical DIFFICULTY, uncertainty, and risk (NOT text length or count of trivial checklist items)."
        ),
        "criteria": COMPLEXITY_LEVELS_V2,
    },
    "urgency": {
        "type": "score",
        "instructions": (
            "Judge TEMPORAL urgency from explicit deadline or live-incident evidence in the request alone."
        ),
        "criteria": URGENCY_LEVELS_V2,
    },
}


def questions_for_revision(revision: int) -> dict[str, Any]:
    if revision == QUESTIONS_REVISION:
        return QUESTIONS_V1
    if revision == QUESTIONS_REVISION_V2:
        return QUESTIONS_V2
    raise ValueError(
        f"questions_revision {revision} não suportada (suportadas: {SUPPORTED_QUESTIONS_REVISIONS})"
    )


def q12_for_revision(revision: int = QUESTIONS_REVISION) -> dict[str, Any]:
    """Retorna o bloco plano Q12 (4 eixos + 8 cap__* individuais) para a revisão solicitada."""
    base = questions_for_revision(revision)
    q: dict[str, Any] = {
        "qos_profile": base["qos_profile"],
        "needs_planning": base["needs_planning"],
        "complexity": base["complexity"],
        "urgency": base["urgency"],
    }
    for cap in CAPABILITY_CATALOG:
        if revision == QUESTIONS_REVISION:
            instr = f"Does this request require the capability '{cap}'?"
        else:
            instr = CAPABILITY_INSTRUCTIONS_V2[cap]
        q[f"cap__{cap}"] = {
            "type": "noul",
            "instructions": instr,
        }
    return q


def questions_digest(revision: int = QUESTIONS_REVISION) -> str:
    """SHA-256 canônico do bloco Q12 para pinning em manifestos de dataset, treino e calibração."""
    blob = json.dumps(q12_for_revision(revision), sort_keys=True, ensure_ascii=False).encode("utf-8")
    return hashlib.sha256(blob).hexdigest()
