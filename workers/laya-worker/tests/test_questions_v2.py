"""Unit tests para QUESTIONS_REVISION=2 e retrocompatibilidade v1 no laya-worker."""

import sys
import tempfile
import time
import unittest
from dataclasses import dataclass
from pathlib import Path
from unittest import mock

WORKER = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(WORKER / "src"))

from laya_worker import adapter, decide  # noqa: E402
from laya_worker.questions import (  # noqa: E402
    CAPABILITY_CATALOG,
    QOS_PROFILES,
    QUESTIONS_REVISION,
    QUESTIONS_REVISION_V2,
    QUESTIONS_V1,
    QUESTIONS_V2,
    SUPPORTED_QUESTIONS_REVISIONS,
    URGENCY_LEVELS_V2,
    q12_for_revision,
    questions_digest,
    questions_for_revision,
)


@dataclass
class FakeIntent:
    request_id: str = "req-v2-1"
    workflow_id: str = "wf-v2-1"
    schema_version: int = 1
    intent_revision: int = 1
    prompt: str = "audit this rust service for auth vulnerabilities by Friday"
    created_at_ns: int = 1_760_000_000_000_000_000
    deadline_ns: int = 1_760_000_600_000_000_000
    questions_revision: int = QUESTIONS_REVISION_V2
    policy_revision: int = 7
    capability_catalog_revision: int = 1
    checkpoint_revision: str = "a" * 64


class QuestionsV2ContractTest(unittest.TestCase):
    def test_v1_preserved_unchanged(self):
        self.assertEqual(QUESTIONS_REVISION, 1)
        self.assertEqual(questions_for_revision(1), QUESTIONS_V1)
        self.assertEqual(
            QUESTIONS_V1["qos_profile"]["criteria"]["QI_CRITICAL"],
            "deadline and reliability-sensitive work",
        )
        self.assertEqual(QUESTIONS_V1["urgency"]["criteria"], ["low", "normal", "high"])
        self.assertEqual(
            QUESTIONS_V1["complexity"]["criteria"],
            ["simple", "moderate", "complex", "very_complex"],
        )

    def test_v2_schema_and_alignment(self):
        self.assertEqual(SUPPORTED_QUESTIONS_REVISIONS, (1, 2))
        q12_v2 = q12_for_revision(2)
        expected_keys = {
            "qos_profile",
            "needs_planning",
            "complexity",
            "urgency",
            *(f"cap__{c}" for c in CAPABILITY_CATALOG),
        }
        self.assertEqual(set(q12_v2.keys()), expected_keys)
        self.assertEqual(list(q12_v2["qos_profile"]["criteria"].keys()), QOS_PROFILES)
        self.assertEqual(len(q12_v2["complexity"]["criteria"]), 4)
        self.assertEqual(len(q12_v2["urgency"]["criteria"]), 3)

        # Alinhamentos críticos com POLICY_V7
        crit_desc = q12_v2["qos_profile"]["criteria"]["QI_CRITICAL"].lower()
        self.assertIn("concrete failure consequence", crit_desc)
        self.assertIn("not qualify", crit_desc)

        urg_criteria = " ".join(q12_v2["urgency"]["criteria"]).lower()
        self.assertNotIn("normal", urg_criteria)
        self.assertIn("no real deadline", urg_criteria)
        self.assertIn("live incident", urg_criteria)

        cx_instr = q12_v2["complexity"]["instructions"].lower()
        self.assertIn("difficulty", cx_instr)
        self.assertIn("not text length", cx_instr)

        for cap in CAPABILITY_CATALOG:
            self.assertEqual(q12_v2[f"cap__{cap}"]["type"], "noul")
            self.assertGreater(len(q12_v2[f"cap__{cap}"]["instructions"]), 40)

    def test_digests_are_deterministic_and_distinct(self):
        d1_a = questions_digest(1)
        d1_b = questions_digest(1)
        d2 = questions_digest(2)
        self.assertEqual(d1_a, d1_b)
        self.assertEqual(len(d1_a), 64)
        self.assertEqual(len(d2), 64)
        self.assertNotEqual(d1_a, d2)

    def test_unsupported_revision_raises(self):
        with self.assertRaises(ValueError):
            questions_for_revision(99)
        with self.assertRaises(ValueError):
            q12_for_revision(0)


class DecideAndAdapterRevisionTest(unittest.TestCase):
    def test_decide_accepts_v2_when_adapter_matches_v2(self):
        laya = adapter.FakeLayaAdapter(questions_revision=2)
        d = decide.decide(FakeIntent(questions_revision=2), laya, now_ns=1_760_000_005_000_000_001)
        self.assertEqual(d["decision_status"], 0)
        self.assertEqual(d["reason_code"], 0)
        self.assertEqual(d["questions_revision"], 2)

    def test_decide_rejects_mismatch_between_intent_v2_and_adapter_v1(self):
        laya_v1 = adapter.FakeLayaAdapter(questions_revision=1)
        d = decide.decide(FakeIntent(questions_revision=2), laya_v1, now_ns=1_760_000_005_000_000_001)
        self.assertEqual(d["decision_status"], 1)
        self.assertEqual(d["reason_code"], 4)  # RC_SCHEMA_MISMATCH

    def test_decide_rejects_mismatch_between_intent_v1_and_adapter_v2(self):
        laya_v2 = adapter.FakeLayaAdapter(questions_revision=2)
        d = decide.decide(FakeIntent(questions_revision=1), laya_v2, now_ns=1_760_000_005_000_000_001)
        self.assertEqual(d["decision_status"], 1)
        self.assertEqual(d["reason_code"], 4)  # RC_SCHEMA_MISMATCH

    def test_real_adapter_passes_v2_questions_and_parses_v2_urgency_keys(self):
        captured_qs = []

        def fake_load(path, expected_sha256=None):
            def system_one(state, qs):
                captured_qs.append(qs)
                return {
                    "answers": {
                        "qos_profile": {
                            "choice": "QI_BALANCED",
                            "probabilities": {"QI_BALANCED": 0.85, "QI_CRITICAL": 0.15},
                        },
                        "needs_planning": {"noul": 0.2},
                        "cap__security_audit": {"noul": 0.92},
                        "complexity": {"score": 2.0},
                        "urgency": {
                            "score": 1.0,
                            "probabilities": {
                                URGENCY_LEVELS_V2[0]: 0.1,
                                URGENCY_LEVELS_V2[1]: 0.8,
                                URGENCY_LEVELS_V2[2]: 0.1,
                            },
                        },
                    }
                }

            return type("FakeAgent", (), {"system_one": staticmethod(system_one)})()

        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp) / "ckpt-v2"
            d.mkdir()
            weights = b"x" * 64
            (d / "model.safetensors").write_bytes(weights)
            for rel in adapter.CHECKPOINT_REQUIRED_FILES:
                if rel != "model.safetensors":
                    p = d / rel
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_text("{}")
            import hashlib
            sha = hashlib.sha256(weights).hexdigest()
            with mock.patch.object(adapter, "_laya_load", fake_load):
                real = adapter.RealLayaAdapter(
                    checkpoint_path=str(d),
                    checkpoint_sha256=sha,
                    questions_revision=2,
                )
                ans = real.decide("audit auth by Friday", time.time_ns() + 60_000_000_000)

        self.assertEqual(len(captured_qs), 1)
        self.assertEqual(captured_qs[0], q12_for_revision(2))
        self.assertAlmostEqual(ans.priority_probabilities[1], 0.8, places=5)
        self.assertTrue(adapter.answer_is_self_consistent(ans))

    def test_unsloth_decision_adapter_verifies_hashes_and_runs_v2(self):
        import hashlib

        captured = []

        def fake_load(path, max_seq_length=2048):
            return ("MODEL", "TOK")

        def fake_predict(model, tok, prompt, qs):
            captured.append((prompt, qs))
            return {
                "qos_profile": {"answer": "QI_BALANCED", "probabilities": {"QI_BALANCED": 0.9, "QI_CRITICAL": 0.1}},
                "needs_planning": {"noul": 0.15},
                "complexity": {"probabilities": {"0: trivial": 0.1, "2: real design": 0.9}},
                "urgency": {"probabilities": {"0: no real deadline": 0.1, "1: concrete": 0.85, "2: active": 0.05}},
                **{f"cap__{c}": {"noul": 0.95 if c == "security_audit" else 0.05} for c in CAPABILITY_CATALOG},
            }

        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp) / "arm_C1_cal"
            d.mkdir()
            w_adapter = b"adapter-weights"
            w_head = b"head-weights"
            (d / "adapter_model.safetensors").write_bytes(w_adapter)
            (d / "joint_head.safetensors").write_bytes(w_head)
            (d / "adapter_config.json").write_text("{}")
            (d / "tokenizer_config.json").write_text("{}")
            cal_p = Path(tmp) / "CALIBRATION_V5.json"
            cal_p.write_text('{"arm": "C1"}')

            sha_a = hashlib.sha256(w_adapter).hexdigest()
            sha_h = hashlib.sha256(w_head).hexdigest()
            sha_cal = hashlib.sha256(cal_p.read_bytes()).hexdigest()

            # Hash errado deve falhar ANTES de carregar
            with self.assertRaises(adapter.CheckpointHashMismatchError):
                adapter.UnslothDecisionAdapter(str(d), "0" * 64)

            with (
                mock.patch.object(adapter, "_unsloth_load", fake_load),
                mock.patch.object(adapter, "_unsloth_predict", fake_predict),
            ):
                u = adapter.UnslothDecisionAdapter(
                    str(d),
                    sha_a,
                    joint_head_sha256=sha_h,
                    calibration_path=str(cal_p),
                    questions_revision=2,
                )
                future_ns = time.time_ns() + 60_000_000_000
                ans = u.decide("audit auth by Friday", future_ns)
                dec = decide.decide(
                    FakeIntent(questions_revision=2, deadline_ns=future_ns),
                    u,
                    now_ns=time.time_ns(),
                )

        self.assertEqual(captured[0][1], q12_for_revision(2))
        self.assertEqual(ans.model_id, "unsloth:arm_C1_cal")
        self.assertEqual(ans.calibration_revision, sha_cal)
        self.assertEqual(dec["decision_status"], 0)
        self.assertEqual(dec["questions_revision"], 2)


if __name__ == "__main__":
    unittest.main()
