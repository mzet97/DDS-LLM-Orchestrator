"""Adapter Laya mockável (T-900-M2-01; ADR-001/D9).

`LayaAdapter` é o ÚNICO ponto de contato com o modelo. O `FakeLayaAdapter`
usa o baseline de regras (determinístico, offline, sem pesos) — é o adapter
dos testes unitários e do shadow de ensaio. O `RealLayaAdapter` importa o SDK
LAZY (sem rede/pesos em unit) e hoje levanta `LayaUnavailableError` até o pin
de versão/checkpoint/hardware (R-LAYA BLOCKED — decisão do usuário).
"""

from __future__ import annotations

import math
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Protocol

from . import rules_baseline
from .questions import (
    CAPABILITY_CATALOG,
    QOS_PROFILES,
    QUESTIONS_REVISION,
    QUESTIONS_V1,
    SUPPORTED_QUESTIONS_REVISIONS,
    URGENCY_LEVELS,
    URGENCY_LEVELS_V2,
    q12_for_revision,
    questions_for_revision,
)


class LayaUnavailableError(RuntimeError):
    """SDK Laya ausente/não pinado — inferência real BLOCKED (R-LAYA)."""


class CheckpointMissingError(LayaUnavailableError):
    """checkpoint_path inexistente (T904/REQ-904-002) — sem fallback."""


class CheckpointIncompleteError(LayaUnavailableError):
    """Diretório do checkpoint sem arquivos exigidos pelo SDK (T904/REQ-904-002)."""


class CheckpointHashMismatchError(LayaUnavailableError):
    """sha256 do model.safetensors diverge do pin esperado (T904/REQ-904-002)."""


class LayaTimeoutError(TimeoutError):
    """Resposta do modelo excedeu o prazo."""


@dataclass
class LayaAnswer:
    """Resposta tipada do Laya para o conjunto QUESTIONS_V1.

    Probabilidades em [0,1]; distribuições somam 1 (tol. 1e-6);
    `complexity_expected`/`urgency_expected` são valores ESPERADOS na escala
    0..3 / 0..2 (score é esperança, NÃO categoria arredondada — contracts.md).
    """

    qos_profile: str
    qos_probabilities: dict[str, float]
    needs_planning_probability: float
    capability_probabilities: dict[str, float]
    capability_answer_confidences: dict[str, float]
    complexity_expected: float
    urgency_expected: float
    priority_probabilities: list[float] = field(default_factory=lambda: [1 / 3, 1 / 3, 1 / 3])
    confidence: float = 0.5
    answer_confidence: float = 0.5
    model_id: str = "rules-baseline-v1"
    checkpoint_revision: str = ""
    # A3: pin da calibração carregada (vazio = sem calibração; shadow)
    calibration_revision: str = ""


class LayaAdapter(Protocol):
    def decide(self, prompt: str, deadline_ns: int) -> LayaAnswer:
        ...


class FakeLayaAdapter:
    """Adapter offline/determinístico sobre o baseline de regras (M2-03).

    Sem rede, sem pesos, sem download — usado por unit tests e shadow de
    ensaio. Confianças fixas e HONESTAMENTE baixas (não calibrado).
    """

    def __init__(self, confidence: float = 0.55,
                 questions_revision: int = QUESTIONS_REVISION) -> None:
        self.confidence = confidence
        self.questions_revision = questions_revision
        self.questions = questions_for_revision(questions_revision)

    def decide(self, prompt: str, deadline_ns: int) -> LayaAnswer:
        pred = rules_baseline.predict(prompt)
        return LayaAnswer(
            qos_profile=pred.qos_profile,
            qos_probabilities=pred.qos_probabilities,
            needs_planning_probability=pred.needs_planning_probability,
            capability_probabilities=pred.capability_probabilities,
            capability_answer_confidences={
                k: 0.5 for k in pred.capability_probabilities
            },
            complexity_expected=pred.complexity_expected,
            urgency_expected=pred.urgency_expected,
            priority_probabilities=pred.priority_probabilities,
            confidence=self.confidence,
            answer_confidence=self.confidence,
            model_id=f"fake:{rules_baseline.MODEL_ID}",
            checkpoint_revision="",
        )


# Pin do checkpoint (R-LAYA DESBLOQUEADO 2026-10-17, autorização do usuário):
CHECKPOINT_SNAPSHOT = "7b928d828b7b0e022f929d9bd2e44165aa270148"
CHECKPOINT_MODEL_SHA256 = "891102d372688fc2a094dac56a384bc537b87c63f21f9f3dac0be2b7cbc8d86c"
CHECKPOINT_CONFIG_SHA256 = "ae287b56bbcf5f8c4f4541ae9dfd00c914c4c48b940b8398c3058af37ba92bbd"
PINNED_SDK = "laya==0.4.10 (Apache-2.0)"

# T904/REQ-904-002: arquivos que o laya==0.4.10 exige num diretório de checkpoint
# (agent.py: rl_agent_config.json + model.safetensors + tokenizer/* + encoder/*).
# Pesos sozinhos NÃO são carregáveis — ver workers/laya-worker/tools/assemble_checkpoint.py.
CHECKPOINT_REQUIRED_FILES = (
    "model.safetensors",
    "rl_agent_config.json",
    "encoder/config.json",
    "tokenizer/tokenizer_config.json",
    "tokenizer/tokenizer.json",
)

# T913/v5: arquivos exigidos num diretório de checkpoint Qwen3.5 via Unsloth FastDecisionModel.
UNSLOTH_REQUIRED_FILES = (
    "adapter_model.safetensors",
    "adapter_config.json",
    "joint_head.safetensors",
    "tokenizer_config.json",
)


def _sha256_file(path: str) -> str:
    """SHA-256 em stream (arquivos de ~842 MB não cabem em slurp)."""
    import hashlib as _h

    h = _h.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def _laya_load(path: str, expected_sha256: dict[str, str] | None = None):
    """Ponto ÚNICO de carga do SDK (injetável nos testes; import LAZY).

    `expected_sha256` usa a verificação NATIVA do SDK ({caminho relativo: hexdigest}).
    """
    import laya

    return laya.load(path, expected_sha256=expected_sha256)


def _unsloth_load(path: str, max_seq_length: int = 2048):
    """Ponto ÚNICO de carga do Unsloth FastDecisionModel (injetável nos testes; import LAZY)."""
    try:
        from unsloth import FastDecisionModel  # type: ignore
    except ImportError as e:
        raise LayaUnavailableError(f"Unsloth FastDecisionModel não instalado ({e})") from e

    model, tokenizer = FastDecisionModel.from_pretrained(
        model_name=path, max_seq_length=max_seq_length
    )
    FastDecisionModel.for_inference(model)
    return model, tokenizer


def _unsloth_predict(model, tokenizer, text: str, questions: dict):
    """Ponto ÚNICO de predição Unsloth (injetável nos testes; import LAZY)."""
    from unsloth import FastDecisionModel  # type: ignore

    return FastDecisionModel.predict(model, tokenizer, text, questions)


def _laya_questions(revision: int = QUESTIONS_REVISION) -> dict:
    """Bloco Q12 no formato do SDK: choice + bateria noul por capability + scores."""
    return q12_for_revision(revision)


class RealLayaAdapter:
    """Adapter do SDK Laya REAL (pinado; desbloqueado por autorização).

    Import LAZY de `laya` (nunca no caminho de unit tests). Dois modos:

    - LOCAL (T904): `checkpoint_path` + `checkpoint_sha256` obrigatórios. O
      sha256 do `model.safetensors` é calculado ANTES do load (erros tipados
      `CheckpointMissingError`/`CheckpointIncompleteError`/
      `CheckpointHashMismatchError`); o load é offline e SEM fallback para o
      ID remoto. Identidade: `model_id` = `local:<dir>` (ou explícito),
      `checkpoint_revision` = hash verificado.
    - LEGADO (sem `checkpoint_path`): ID remoto do BASE pinado — mantido para
      reprodução dos experimentos de calibração v1–v4.

    Timeout: inferência roda em thread com prazo derivado do deadline da
    intenção (`LayaTimeoutError` tipado).

    Nota de calibração (honestidade/D10): as calibrações existentes (v1–v4)
    pertencem ao BASE; sem calibração vinculada ao checkpoint carregado,
    `calibration_revision` fica vazia e o validator Rust mantém a decisão em
    shadow.
    """

    EXPECTED_SDK = PINNED_SDK
    MODEL_ID = "convaiinnovations/laya"

    def __init__(self, checkpoint_sha256: str | None = None,
                 calibration_path: str | None = None,
                 checkpoint_path: str | None = None,
                 model_id: str | None = None,
                 questions_revision: int = QUESTIONS_REVISION) -> None:
        self.checkpoint_sha256 = checkpoint_sha256 or CHECKPOINT_MODEL_SHA256
        if len(self.checkpoint_sha256) != 64:
            raise LayaUnavailableError(
                "checkpoint_sha256 deve ser o sha256 hex (64) do model.safetensors"
            )
        if questions_revision not in SUPPORTED_QUESTIONS_REVISIONS:
            raise ValueError(
                f"questions_revision {questions_revision} não suportada "
                f"(suportadas: {SUPPORTED_QUESTIONS_REVISIONS})"
            )
        self.questions_revision = questions_revision
        self.questions = questions_for_revision(questions_revision)
        self._agent = None
        # A3: calibração opcional — se fornecida, o pin vira o
        # calibration_revision (validador Rust só aceita pin casando).
        self.calibration_path = calibration_path
        self.calibration_pin = ""
        if calibration_path:
            import hashlib as _h
            from pathlib import Path as _P
            blob = _P(calibration_path).read_bytes()
            self.calibration_pin = _h.sha256(blob).hexdigest()

        # T904/REQ-904-001: modo local EXPLÍCITO. Sem checkpoint_path, o modo
        # legado (ID remoto do BASE, reprodução de experimentos) é preservado.
        self.checkpoint_dir = ""
        self._expected_digests: dict[str, str] | None = None
        if checkpoint_path is None:
            self.model_id = model_id or self.MODEL_ID
            return

        path = Path(checkpoint_path)
        if path.is_file():  # aceita <dir>/model.safetensors ou o diretório
            path = path.parent
        if not path.is_dir():
            raise CheckpointMissingError(f"checkpoint_path inexistente: {checkpoint_path}")
        missing = [rel for rel in CHECKPOINT_REQUIRED_FILES if not (path / rel).is_file()]
        if missing:
            raise CheckpointIncompleteError(
                f"checkpoint incompleto em {path}; faltam (monte com "
                f"tools/assemble_checkpoint.py): {', '.join(missing)}"
            )
        got = _sha256_file(str(path / "model.safetensors"))
        if got != self.checkpoint_sha256:
            raise CheckpointHashMismatchError(
                f"checkpoint divergente do pin: {got} != {self.checkpoint_sha256}"
            )
        self.checkpoint_dir = str(path.resolve())
        self._expected_digests = {"model.safetensors": got}
        self.checkpoint_sha256 = got
        self.model_id = model_id or f"local:{path.name}"

    def _load(self):
        if self._agent is not None:
            return self._agent
        if self.checkpoint_dir:
            return self._load_local()
        try:
            import laya
        except ImportError as e:
            raise LayaUnavailableError(
                f"SDK Laya não instalado ({e}); esperado: {self.EXPECTED_SDK}"
            ) from e
        import glob as _glob

        snaps = _glob.glob(
            f"{_home_hf()}/hub/models--convaiinnovations--laya/snapshots/*/model.safetensors"
        )
        if snaps:
            got = _sha256_file(snaps[0])
            if got != self.checkpoint_sha256:
                raise CheckpointHashMismatchError(
                    f"checkpoint divergente do pin: {got} != {self.checkpoint_sha256}"
                )
        self._agent = _laya_load(self.MODEL_ID)
        if self.calibration_path:
            self._agent.load_calibration(self.calibration_path)
        return self._agent

    def _load_local(self):
        """T904/REQ-904-002+003: carrega SÓ o diretório local verificado.

        Hash conferido no __init__ ANTES daqui; offline forçado durante o load
        (sem registry/alias/rede); o path com separador faz o SDK tratar como
        checkpoint local. Nenhum fallback para `convaiinnovations/laya`.
        """
        import os as _os

        saved = {k: _os.environ.get(k) for k in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE")}
        for k in saved:
            _os.environ[k] = "1"
        try:
            self._agent = _laya_load(self.checkpoint_dir,
                                     expected_sha256=self._expected_digests)
        finally:
            for k, prev in saved.items():
                if prev is None:
                    _os.environ.pop(k, None)
                else:
                    _os.environ[k] = prev
        if self.calibration_path:
            self._agent.load_calibration(self.calibration_path)
        return self._agent

    def decide(self, prompt: str, deadline_ns: int) -> LayaAnswer:
        import concurrent.futures as _cf
        import time as _time

        agent = self._load()
        questions = _laya_questions(self.questions_revision)
        budget_s = None
        if deadline_ns > 0:
            now = _time.time_ns()
            if deadline_ns <= now:
                raise LayaTimeoutError("deadline da intenção já vencido")
            budget_s = max(0.05, (deadline_ns - now) / 1e9)

        with _cf.ThreadPoolExecutor(max_workers=1) as pool:
            fut = pool.submit(agent.system_one, {"text": prompt}, questions)
            try:
                result = fut.result(timeout=budget_s)
            except _cf.TimeoutError as e:
                raise LayaTimeoutError(
                    f"inferência excedeu {budget_s:.1f}s do deadline"
                ) from e

        answers = result.get("answers", {})

        def _choice(name):
            a = answers.get(name, {})
            probs = {k: float(v) for k, v in (a.get("probabilities") or {}).items()}
            if not probs:
                probs = {a.get("choice", "QI_BALANCED"): 1.0}
            total = sum(probs.values()) or 1.0
            probs = {k: v / total for k, v in probs.items()}
            return a.get("choice", "QI_BALANCED"), probs, a

        qos_profile, qos_probs, qos_ans = _choice("qos_profile")
        # domínio completo 0..1 (ordem do contrato):
        full = {p: qos_probs.get(p, 0.0) for p in QOS_PROFILES}
        total = sum(full.values())
        if total > 0:
            full = {k: v / total for k, v in full.items()}

        needs = float(answers.get("needs_planning", {}).get("noul", 0.0))

        cap_probs, cap_conf = {}, {}
        for cap in CAPABILITY_CATALOG:
            a = answers.get(f"cap__{cap}", {})
            p = float(a.get("noul", 0.0))
            if 0.0 <= p <= 1.0:
                cap_probs[cap] = p
                cap_conf[cap] = float(a.get("answer_confidence", p))

        def _score_expected(name):
            a = answers.get(name, {})
            return float(a.get("score", 1.0)), {
                k: float(v) for k, v in (a.get("probabilities") or {}).items()
            }

        complexity, _ = _score_expected("complexity")
        urgency, urgency_probs = _score_expected("urgency")
        def _urg_prob(idx: int) -> float:
            for key in (str(idx), URGENCY_LEVELS[idx], URGENCY_LEVELS_V2[idx]):
                if key in urgency_probs:
                    return urgency_probs[key]
            return 1 / 3

        prio3 = [_urg_prob(0), _urg_prob(1), _urg_prob(2)]
        s = sum(prio3) or 1.0
        prio3 = [p / s for p in prio3]

        answer = LayaAnswer(
            qos_profile=qos_profile,
            qos_probabilities=full,
            needs_planning_probability=min(1.0, max(0.0, needs)),
            capability_probabilities=cap_probs,
            capability_answer_confidences=cap_conf,
            complexity_expected=min(3.0, max(0.0, complexity)),
            urgency_expected=min(2.0, max(0.0, urgency)),
            priority_probabilities=prio3,
            confidence=float(qos_ans.get("confidence", 0.0)),
            answer_confidence=float(qos_ans.get("answer_confidence", 0.0)),
            model_id=self.model_id,
            checkpoint_revision=self.checkpoint_sha256,
            calibration_revision=self.calibration_pin,
        )
        if not answer_is_self_consistent(answer):
            raise ValueError("resposta do Laya fora do domínio (verifique checkpoint)")
        return answer


class UnslothDecisionAdapter:
    """Adapter local fail-closed para checkpoints Qwen3.5 treinados via Unsloth FastDecisionModel (v5/T913).

    Verifica SHA-256 de `adapter_model.safetensors` (e opcionalmente `joint_head.safetensors`)
    ANTES do carregamento, força modo offline (`HF_HUB_OFFLINE=1`/`TRANSFORMERS_OFFLINE=1`)
    e usa `q12_for_revision(questions_revision)` (default: revisão 2).
    """

    def __init__(
        self,
        checkpoint_path: str,
        checkpoint_sha256: str,
        *,
        joint_head_sha256: str | None = None,
        calibration_path: str | None = None,
        model_id: str | None = None,
        questions_revision: int = 2,
        max_seq_length: int = 2048,
    ) -> None:
        if not checkpoint_sha256 or len(checkpoint_sha256) != 64:
            raise LayaUnavailableError(
                "checkpoint_sha256 deve ser o sha256 hex (64) do adapter_model.safetensors"
            )
        if questions_revision not in SUPPORTED_QUESTIONS_REVISIONS:
            raise ValueError(
                f"questions_revision {questions_revision} não suportada "
                f"(suportadas: {SUPPORTED_QUESTIONS_REVISIONS})"
            )
        path = Path(checkpoint_path)
        if path.is_file():
            path = path.parent
        if not path.is_dir():
            raise CheckpointMissingError(f"checkpoint_path inexistente: {checkpoint_path}")

        missing = [rel for rel in UNSLOTH_REQUIRED_FILES if not (path / rel).is_file()]
        if missing:
            raise CheckpointIncompleteError(
                f"checkpoint Unsloth incompleto em {path}; faltam: {', '.join(missing)}"
            )

        got_adapter = _sha256_file(str(path / "adapter_model.safetensors"))
        if got_adapter != checkpoint_sha256:
            raise CheckpointHashMismatchError(
                f"adapter_model.safetensors divergente do pin: {got_adapter} != {checkpoint_sha256}"
            )
        if joint_head_sha256 is not None:
            got_head = _sha256_file(str(path / "joint_head.safetensors"))
            if got_head != joint_head_sha256:
                raise CheckpointHashMismatchError(
                    f"joint_head.safetensors divergente do pin: {got_head} != {joint_head_sha256}"
                )

        self.checkpoint_dir = str(path.resolve())
        self.checkpoint_sha256 = got_adapter
        self.questions_revision = questions_revision
        self.questions = questions_for_revision(questions_revision)
        self.max_seq_length = max_seq_length
        self.model_id = model_id or f"unsloth:{path.name}"
        self.calibration_path = calibration_path
        self.calibration_pin = ""
        if calibration_path:
            import hashlib as _h

            blob = Path(calibration_path).read_bytes()
            self.calibration_pin = _h.sha256(blob).hexdigest()
        self._loaded: tuple[Any, Any] | None = None

    def _load(self):
        if self._loaded is not None:
            return self._loaded
        import os as _os

        saved = {k: _os.environ.get(k) for k in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE")}
        for k in saved:
            _os.environ[k] = "1"
        try:
            self._loaded = _unsloth_load(self.checkpoint_dir, max_seq_length=self.max_seq_length)
        finally:
            for k, prev in saved.items():
                if prev is None:
                    _os.environ.pop(k, None)
                else:
                    _os.environ[k] = prev
        return self._loaded

    def decide(self, prompt: str, deadline_ns: int) -> LayaAnswer:
        import concurrent.futures as _cf
        import time as _time

        model, tokenizer = self._load()
        questions = _laya_questions(self.questions_revision)
        budget_s = None
        if deadline_ns > 0:
            now = _time.time_ns()
            if deadline_ns <= now:
                raise LayaTimeoutError("deadline da intenção já vencido")
            budget_s = max(0.05, (deadline_ns - now) / 1e9)

        with _cf.ThreadPoolExecutor(max_workers=1) as pool:
            fut = pool.submit(_unsloth_predict, model, tokenizer, prompt, questions)
            try:
                answers = fut.result(timeout=budget_s)
            except _cf.TimeoutError as e:
                raise LayaTimeoutError(
                    f"inferência Unsloth excedeu {budget_s:.1f}s do deadline"
                ) from e

        qos_ans = answers.get("qos_profile", {})
        qos_profile = qos_ans.get("choice") or qos_ans.get("answer") or "QI_BALANCED"
        raw_qos_probs = {k: float(v) for k, v in (qos_ans.get("probabilities") or {}).items()}
        full = {p: raw_qos_probs.get(p, 0.0) for p in QOS_PROFILES}
        tot = sum(full.values())
        if tot > 0:
            full = {k: v / tot for k, v in full.items()}
        else:
            full = {p: (1.0 if p == qos_profile else 0.0) for p in QOS_PROFILES}

        needs = float(answers.get("needs_planning", {}).get("noul", 0.0))
        cap_probs, cap_conf = {}, {}
        for cap in CAPABILITY_CATALOG:
            a = answers.get(f"cap__{cap}", {})
            p = float(a.get("noul", 0.0))
            if 0.0 <= p <= 1.0:
                cap_probs[cap] = p
                cap_conf[cap] = float(a.get("answer_confidence", max(p, 1.0 - p)))

        def _score_and_probs(name: str, max_idx: int) -> tuple[float, dict[int, float]]:
            a = answers.get(name, {})
            probs: dict[int, float] = {}
            for k, v in (a.get("probabilities") or {}).items():
                ks = str(k).strip()
                if ks.isdigit():
                    probs[int(ks)] = float(v)
                elif len(ks) >= 2 and ks[0].isdigit() and ks[1] == ":":
                    probs[int(ks[0])] = float(v)
                elif ks in URGENCY_LEVELS:
                    probs[URGENCY_LEVELS.index(ks)] = float(v)
            if probs:
                s_tot = sum(probs.values()) or 1.0
                probs = {i: v / s_tot for i, v in probs.items()}
                expected = sum(i * v for i, v in probs.items())
            else:
                expected = float(a.get("score", 0.0))
            return min(float(max_idx), max(0.0, expected)), probs

        complexity, _ = _score_and_probs("complexity", 3)
        urgency, u_probs = _score_and_probs("urgency", 2)
        prio3 = [u_probs.get(0, 1 / 3), u_probs.get(1, 1 / 3), u_probs.get(2, 1 / 3)]
        ps = sum(prio3) or 1.0
        prio3 = [v / ps for v in prio3]

        conf = float(qos_ans.get("confidence", max(full.values())))
        ans_conf = float(qos_ans.get("answer_confidence", conf))
        answer = LayaAnswer(
            qos_profile=qos_profile,
            qos_probabilities=full,
            needs_planning_probability=min(1.0, max(0.0, needs)),
            capability_probabilities=cap_probs,
            capability_answer_confidences=cap_conf,
            complexity_expected=complexity,
            urgency_expected=urgency,
            priority_probabilities=prio3,
            confidence=min(1.0, max(0.0, conf)),
            answer_confidence=min(1.0, max(0.0, ans_conf)),
            model_id=self.model_id,
            checkpoint_revision=self.checkpoint_sha256,
            calibration_revision=self.calibration_pin,
        )
        if not answer_is_self_consistent(answer):
            raise ValueError("resposta Unsloth fora do domínio (verifique checkpoint)")
        return answer


def _home_hf() -> str:
    import os

    return os.environ.get(
        "HF_HOME", os.path.expanduser("~/.cache/huggingface")
    )


def answer_is_self_consistent(a: LayaAnswer) -> bool:
    """Validação LOCAL do adapter (D10: dado não confiável até validação)."""
    def ok(p: float) -> bool:
        return math.isfinite(p) and 0.0 <= p <= 1.0

    if a.qos_profile not in QOS_PROFILES:
        return False
    if a.qos_profile not in a.qos_probabilities:
        return False
    if set(a.qos_probabilities) - set(QOS_PROFILES):
        return False
    if set(a.capability_probabilities) - set(CAPABILITY_CATALOG):
        return False
    if any(not ok(p) for p in a.qos_probabilities.values()):
        return False
    if abs(sum(a.qos_probabilities.values()) - 1.0) > 1e-6:
        return False
    if not ok(a.needs_planning_probability):
        return False
    if any(not ok(p) for p in a.capability_probabilities.values()):
        return False
    if any(not ok(p) for p in a.capability_answer_confidences.values()):
        return False
    if not (0.0 <= a.complexity_expected <= 3.0) or not (0.0 <= a.urgency_expected <= 2.0):
        return False
    if len(a.priority_probabilities) != 3 or any(not ok(p) for p in a.priority_probabilities):
        return False
    if abs(sum(a.priority_probabilities) - 1.0) > 1e-6:
        return False
    if not ok(a.confidence) or not ok(a.answer_confidence):
        return False
    return True
