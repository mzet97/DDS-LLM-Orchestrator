"""Teste diferencial de paridade (REQ-PARITY-001/002) — offline, sem inferência."""

from __future__ import annotations

import unittest
from dataclasses import replace

from baselines import canonical as cn


def seq_workflow(**overrides) -> cn.CanonicalWorkflow:
    wf = cn.from_prompt_files(
        workflow_id="wf-seq-caso-04",
        case_id="caso-04",
        steps=cn.SEQ_STEPS,
        model_requested="z-ai/glm-5.3",
        model_resolved="z-ai/glm-5.3",
        max_output_tokens=512,
    )
    return replace(wf, **overrides) if overrides else wf


class CanonicalRepresentationTest(unittest.TestCase):
    def test_hash_is_stable_and_mutation_sensitive(self):
        a = seq_workflow()
        b = seq_workflow()
        self.assertEqual(a.hash(), b.hash())
        self.assertEqual(len(a.hash()), 64)

        node = a.nodes[0]
        mutated_nodes = (replace(node, max_output_tokens=526),) + a.nodes[1:]
        mutated = replace(a, nodes=mutated_nodes)
        self.assertNotEqual(mutated.hash(), a.hash())

    def test_canonical_form_does_not_contain_the_framework(self):
        payload = seq_workflow().canonical_json()
        for arm in ("dds", "maf", "langgraph"):
            self.assertNotIn(arm, payload.lower())

    def test_validation_detects_structural_problems(self):
        good = seq_workflow()
        self.assertEqual(cn.validate(good), [])

        node_b = good.nodes[1]
        broken = replace(good, nodes=(good.nodes[0], replace(node_b, depends_on=("Z",)), good.nodes[2]))
        self.assertTrue(any("dependencia inexistente" in p for p in cn.validate(broken)))

        no_model = replace(good, nodes=(replace(good.nodes[0], model_resolved=""),) + good.nodes[1:])
        self.assertTrue(any("modelo resolvido ausente" in p for p in cn.validate(no_model)))

        no_output = replace(good, nodes=(replace(good.nodes[0], outputs=()),) + good.nodes[1:])
        self.assertTrue(any("nenhuma saida declarada" in p for p in cn.validate(no_output)))

    def test_cycle_is_detected(self):
        good = seq_workflow()
        cyc = replace(good, nodes=(replace(good.nodes[0], depends_on=("C",)),) + good.nodes[1:])
        self.assertTrue(any("ciclo" in p for p in cn.validate(cyc)))

    def test_three_arms_with_the_same_canonical_form_are_equal(self):
        arms = {arm: seq_workflow() for arm in ("dds", "maf", "langgraph")}
        self.assertEqual(cn.compare_projections(arms), [])

    def test_negative_control_detects_a_single_arm_divergence(self):
        good = seq_workflow()
        divergent = replace(
            good,
            nodes=(good.nodes[0], good.nodes[1], replace(good.nodes[2], max_output_tokens=526)),
        )
        arms = {"dds": good, "maf": good, "langgraph": divergent}
        problems = cn.compare_projections(arms)
        self.assertTrue(any("langgraph" in p for p in problems))
        self.assertTrue(any("C" in p for p in problems))

    def test_prompt_change_is_detected(self):
        good = seq_workflow()
        changed = replace(
            good,
            nodes=(good.nodes[0], replace(good.nodes[1], prompt_user_template="OUTRO PROMPT"), good.nodes[2]),
        )
        problems = cn.compare_projections({"dds": good, "maf": changed})
        self.assertTrue(any("B" in p for p in problems))


if __name__ == "__main__":
    unittest.main()
