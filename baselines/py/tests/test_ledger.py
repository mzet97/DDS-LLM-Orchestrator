"""Testes do ledger Python (mesmo esquema e invariante do lado Rust)."""

from __future__ import annotations

import tempfile
import threading
import unittest
from pathlib import Path

from baselines.ledger import BudgetExceeded, IncidentOpen, Ledger, LedgerError


def ledger_path(tag: str) -> Path:
    return Path(tempfile.mkdtemp(prefix=f"ledger-py-{tag}-")) / "campaign.db"


class LedgerTest(unittest.TestCase):
    def test_reserve_and_reconcile_known_cost(self):
        path = ledger_path("ok")
        ledger = Ledger(path)
        ledger.create_campaign("c1", 1_000)
        ledger.authorize("c1", "development", 1_000, "autor")

        r = ledger.reserve("c1", "development", "p1", "maf", 400)
        st = ledger.status("c1")
        self.assertEqual(st["outstanding_micro_usd"], 400)
        self.assertEqual(st["confirmed_micro_usd"], 0)

        ledger.reconcile(r, 250, {"framework": "maf"})
        st = ledger.status("c1")
        self.assertEqual(st["confirmed_micro_usd"], 250)
        self.assertEqual(st["outstanding_micro_usd"], 0)
        self.assertEqual(st["remaining_micro_usd"], 750)
        ledger.close()

    def test_reservation_above_budget_is_rejected(self):
        ledger = Ledger(ledger_path("over"))
        ledger.create_campaign("c1", 1_000)
        ledger.authorize("c1", "development", 1_000, "autor")
        ledger.reserve("c1", "development", "p1", "maf", 700)
        with self.assertRaises(BudgetExceeded):
            ledger.reserve("c1", "development", "p1", "maf", 400)
        ledger.close()

    def test_unknown_cost_never_becomes_zero(self):
        ledger = Ledger(ledger_path("unknown"))
        ledger.create_campaign("c1", 1_000)
        ledger.authorize("c1", "development", 1_000, "autor")
        r = ledger.reserve("c1", "development", "p1", "langgraph", 300)
        ledger.reconcile(r, None, {"framework": "langgraph"})
        st = ledger.status("c1")
        self.assertEqual(st["confirmed_micro_usd"], 0)
        self.assertEqual(st["outstanding_micro_usd"], 300)
        self.assertEqual(st["unknown_reservations"], 1)
        with self.assertRaises(LedgerError):
            ledger.release(r, "evidencia")
        ledger.close()

    def test_cost_above_reservation_opens_incident_and_blocks_admissions(self):
        ledger = Ledger(ledger_path("incident"))
        ledger.create_campaign("c1", 1_000)
        ledger.authorize("c1", "development", 1_000, "autor")
        r = ledger.reserve("c1", "development", "p1", "maf", 100)
        ledger.reconcile(r, 400, {"framework": "maf"})
        self.assertEqual(len(ledger.open_incidents("c1")), 1)
        with self.assertRaises(IncidentOpen):
            ledger.reserve("c1", "development", "p1", "maf", 10)
        self.assertGreaterEqual(ledger.resolve_incident("c1", "cobranca confirmada"), 1)
        self.assertEqual(ledger.open_incidents("c1"), [])
        self.assertEqual(ledger.status("c1")["confirmed_micro_usd"], 400)
        ledger.close()

    def test_missing_campaign_or_authorization_is_fail_closed(self):
        ledger = Ledger(ledger_path("failclosed"))
        with self.assertRaises(LedgerError):
            ledger.reserve("nao-existe", "development", "p1", "maf", 1)
        ledger.create_campaign("c1", 1_000)
        with self.assertRaises(LedgerError):
            ledger.reserve("c1", "smoke", "p1", "maf", 1)
        ledger.close()

    def test_concurrent_threads_preserve_the_invariant(self):
        path = ledger_path("threads")
        ledger = Ledger(path)
        ledger.create_campaign("c1", 10_000)
        ledger.authorize("c1", "development", 10_000, "autor")
        ledger.close()

        counts: list[int] = []
        lock = threading.Lock()

        def worker(idx: int) -> None:
            own = Ledger(path)
            ok = 0
            for _ in range(25):
                try:
                    own.reserve("c1", "development", f"p{idx}", "maf", 100)
                    ok += 1
                except LedgerError:
                    pass
            own.close()
            with lock:
                counts.append(ok)

        threads = [threading.Thread(target=worker, args=(i,)) for i in range(8)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()

        ledger = Ledger(path)
        st = ledger.status("c1")
        self.assertEqual(sum(counts), 100)
        self.assertEqual(st["outstanding_micro_usd"], 10_000)
        self.assertLessEqual(
            st["confirmed_micro_usd"] + st["outstanding_micro_usd"], st["authorized_micro_usd"]
        )
        ledger.close()

    def test_state_survives_reopen(self):
        path = ledger_path("reopen")
        ledger = Ledger(path)
        ledger.create_campaign("c1", 1_000)
        ledger.authorize("c1", "development", 1_000, "autor")
        r = ledger.reserve("c1", "development", "p1", "maf", 400)
        ledger.reconcile(r, 400, {"framework": "maf"})
        ledger.close()

        reopened = Ledger(path)
        st = reopened.status("c1")
        self.assertEqual(st["confirmed_micro_usd"], 400)
        self.assertEqual(st["authorized_micro_usd"], 1_000)
        reopened.close()


if __name__ == "__main__":
    unittest.main()
