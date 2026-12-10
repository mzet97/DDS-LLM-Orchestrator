"""Testes da captura e comparação de requisições (FIX17) — offline."""

from __future__ import annotations

import json
import unittest
import urllib.request

from baselines.request_capture import (
    CaptureServer,
    compare_requests,
    message_order,
    normalize,
)


def base_request(**over) -> dict:
    body = {
        "model": "z-ai/glm-5.3",
        "messages": [
            {"role": "system", "content": "Voce e o analista."},
            {"role": "user", "content": "ENTRADA: texto"},
        ],
        "max_tokens": 512,
        "temperature": 0.0,
        "top_p": 1.0,
        "stream": True,
    }
    body.update(over)
    return body


class CaptureTest(unittest.TestCase):
    def test_server_records_the_serialized_body_without_secrets(self):
        with CaptureServer() as server:
            req = urllib.request.Request(
                f"{server.url}/chat/completions",
                data=json.dumps(base_request()).encode(),
                headers={"Content-Type": "application/json", "Authorization": "Bearer SEGREDO"},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=10) as resp:
                payload = json.loads(resp.read().decode())
        self.assertEqual(payload["choices"][0]["message"]["content"], "RESPOSTA-DETERMINISTICA")
        self.assertEqual(len(server.requests), 1)
        recorded = server.requests[0]
        self.assertNotIn("SEGREDO", json.dumps(recorded))
        self.assertEqual(recorded["body"]["model"], "z-ai/glm-5.3")

    def test_normalize_keeps_roles_and_order(self):
        n = normalize(base_request())
        self.assertEqual([m["role"] for m in n["messages"]], ["system", "user"])
        self.assertEqual(message_order(base_request()), ["system", "user"])

    def test_identical_requests_have_no_divergence(self):
        arms = {"dds": base_request(), "maf": base_request(), "langgraph": base_request()}
        divergences, documented = compare_requests(arms)
        self.assertEqual(divergences, [])
        self.assertEqual(documented, [])

    def test_negative_controls_are_detected(self):
        cases = {
            "model": base_request(model="outro/modelo"),
            "max_tokens": base_request(max_tokens=526),
            "temperature": base_request(temperature=0.7),
            "top_p": base_request(top_p=0.9),
            "stream": base_request(stream=False),
            "response_format": base_request(response_format={"type": "json_object"}),
            "tools": base_request(tools=[{"type": "function"}]),
            "tool_choice": base_request(tool_choice="auto"),
        }
        for field, mutated in cases.items():
            with self.subTest(field=field):
                divergences, _ = compare_requests({"dds": base_request(), "maf": mutated})
                self.assertTrue(any(field in d for d in divergences), divergences)

    def test_role_and_order_divergences_are_detected(self):
        role = base_request()
        role["messages"][0]["role"] = "user"
        divergences, _ = compare_requests({"dds": base_request(), "maf": role})
        self.assertTrue(any("messages" in d for d in divergences))

        order = base_request()
        order["messages"] = list(reversed(order["messages"]))
        divergences, _ = compare_requests({"dds": base_request(), "langgraph": order})
        self.assertTrue(any("messages" in d for d in divergences))

    def test_content_divergence_is_detected(self):
        other = base_request()
        other["messages"][1]["content"] = "ENTRADA: outro texto"
        divergences, _ = compare_requests({"dds": base_request(), "maf": other})
        self.assertTrue(any("messages" in d for d in divergences))

    def test_python_arm_payload_matches_the_shared_fixture(self):
        import json
        from pathlib import Path

        from baselines.providers.openrouter import OpenRouterClient
        from baselines.systems.assembly import build_messages, load_prompt

        root = Path(__file__).resolve().parents[3]
        fixture = json.loads(
            (root / "specs/experimental-readiness/evidence/parity_request_fixture.json").read_text(
                encoding="utf-8"
            )
        )
        prompts_dir = root / "baselines/py/baselines/prompts"
        system = load_prompt(str(prompts_dir), fixture["prompt_file"])
        messages = build_messages(system, fixture["entry"])

        client = OpenRouterClient.__new__(OpenRouterClient)
        client.model = fixture["expected_model"]
        client.temperature = fixture["expected_temperature"]
        client.max_tokens = fixture["expected_max_tokens"]
        client.seed = None
        payload = client._payload(messages, stream=True)

        self.assertEqual(payload["model"], fixture["expected_model"])
        self.assertEqual(payload["max_tokens"], fixture["expected_max_tokens"])
        self.assertEqual(payload["temperature"], fixture["expected_temperature"])
        self.assertEqual([m["role"] for m in payload["messages"]], fixture["expected_roles"])
        self.assertEqual(payload["messages"][0]["content"], system)
        self.assertEqual(
            payload["messages"][1]["content"],
            fixture["expected_user_prefix"] + fixture["entry"],
        )

    def test_framework_specific_fields_are_reported_as_documented(self):
        other = base_request(provider={"order": ["wafer"]})
        divergences, documented = compare_requests({"dds": base_request(), "maf": other})
        self.assertEqual(divergences, [])
        self.assertTrue(any("provider" in d for d in documented))


if __name__ == "__main__":
    unittest.main()
