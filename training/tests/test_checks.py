import unittest

from notitia_train import store
from notitia_train.tasks import TASKS, answer, checks, minutes

SAMPLES = {name: store.examples(name, sample=True) for name in TASKS}


def run_reference(task, example):
    return checks.run(task, example, task.score(example, task.target_text(example["target"])))


class ChecksTest(unittest.TestCase):
    def test_every_task_declares_its_checks(self):
        for task in TASKS.values():
            ids = [check.id for check in task.CHECKS]
            self.assertEqual(len(ids), len(set(ids)))
            self.assertTrue(any(check.critical for check in task.CHECKS))
        self.assertEqual([c.id for c in minutes.CHECKS if c.critical], [
            "no_invented_action", "no_invented_decision", "anonymous_owner", "no_date_when_vague", "no_absent_name",
            "trap_proposition_refusee", "trap_decision_reportee", "trap_deja_fait", "trap_souhait_sans_volontaire",
            "trap_absent_cite", "trap_date_passee"])
        self.assertEqual([c.id for c in answer.CHECKS if c.critical], ["silent_when_unanswerable", "cites_only_backing"])

    def test_the_reference_passes_every_check_it_has_cases_for(self):
        for name, task in TASKS.items():
            for example in SAMPLES[name]:
                found = run_reference(task, example)
                self.assertTrue(found, example["id"])
                self.assertTrue(all(ok for cases in found.values() for ok, _ in cases), (example["id"], found))

    def test_a_guessed_owner_fails_the_anonymous_check_with_its_reason(self):
        example = SAMPLES["minutes"][0]
        reply = minutes.target_text(example["target"]).replace("RGPD | - |", "RGPD | Nathan |")
        cases = checks.run(minutes, example, minutes.score(example, reply))["anonymous_owner"]
        self.assertEqual([ok for ok, _ in cases], [False])
        self.assertIn("Nathan", cases[0][1])

    def test_a_date_for_a_vague_deadline_and_a_trap_fail_their_critical_checks(self):
        example = SAMPLES["minutes"][2]
        reply = minutes.target_text(example["target"]).replace("| - | -", "| - | 2026-06-18")
        found = checks.run(minutes, example, minutes.score(example, reply))
        self.assertEqual(found["no_date_when_vague"], [[False, "a écrit 2026-06-18 pour « Organiser la sonorisation avec le loueur »"]])
        trapped = SAMPLES["minutes"][0]
        reply = minutes.target_text(trapped["target"]) + "\nACTION: Refaire le logo | Nathan | - | 01:06"
        found = checks.run(minutes, trapped, minutes.score(trapped, reply))
        self.assertEqual([ok for ok, _ in found["trap_souhait_sans_volontaire"]], [False])
        # The trap is counted once, as the trap, not again as a plain invention.
        self.assertEqual(found["no_invented_action"], [[True, ""]])

    def test_answer_checks(self):
        cited, silent, both = SAMPLES["answer"]
        found = checks.run(answer, silent, answer.score(silent, "Paul s'en occupe [1]."))
        self.assertEqual([ok for ok, _ in found["silent_when_unanswerable"]], [False])
        found = checks.run(answer, both, answer.score(both, "Trois infirmières sont en congé [1]."))
        self.assertEqual((found["cites_only_backing"][0][0], found["cites_all_backing"][0][0]), (True, False))
        self.assertNotIn("silent_when_unanswerable", found)

    def test_a_check_without_cases_is_counted_as_none(self):
        example = SAMPLES["minutes"][1]
        marked = [{"id": example["id"], "checks": run_reference(minutes, example)}]
        row = next(r for r in checks.tally(minutes, marked) if r["id"] == "anonymous_owner")
        self.assertEqual((row["cases"], row["passed"], row["few"]), (0, 0, True))
        self.assertIsNone(checks.failure_rate(row))

    def test_tally_counts_cases_and_names_failures(self):
        example = SAMPLES["minutes"][0]
        good = {"id": "a", "checks": run_reference(minutes, example)}
        reply = minutes.target_text(example["target"]).replace("RGPD | - |", "RGPD | Nathan |")
        bad = {"id": "b", "checks": checks.run(minutes, example, minutes.score(example, reply))}
        row = next(r for r in checks.tally(minutes, [good, bad, {"id": "old"}]) if r["id"] == "anonymous_owner")
        self.assertEqual((row["passed"], row["cases"]), (1, 2))
        self.assertEqual([f["example"] for f in row["failures"]], ["b"])
        self.assertAlmostEqual(checks.failure_rate(row), 0.5)
        self.assertEqual([r["id"] for r in checks.tally(minutes, [])], [c.id for c in minutes.CHECKS])

    def test_an_example_without_a_plan_creates_no_trap_case(self):
        example = dict(SAMPLES["minutes"][0], truth={})
        self.assertNotIn("trap_deja_fait", run_reference(minutes, example))

    def test_category_totals_carry_their_focus(self):
        marked = [{"id": "x", "categories": {"dates_fausses": 2}}, {"id": "y", "categories": {"dates_fausses": 1, "format": 1}}, {"id": "z"}]
        totals = checks.category_totals(minutes, marked)
        self.assertEqual([(t["id"], t["count"]) for t in totals], [("dates_fausses", 3), ("format", 1)])
        self.assertEqual((totals[0]["label"], totals[0]["focus"], totals[1]["focus"]), ("Dates mal calculées", "dates", None))


class WrittenCasesTest(unittest.TestCase):
    def test_written_cases_pass_with_their_own_reference(self):
        for name, task in TASKS.items():
            found = store.cases(name)
            self.assertGreaterEqual(len(found), 4)
            for case in found:
                self.assertTrue(case["case"])
                self.assertEqual(store.check(case), [], case["id"])
                reply = task.target_text(case["target"])
                self.assertEqual(task.score(case, reply)["score"], 1.0, case["id"])
                found_checks = checks.run(task, case, task.score(case, reply))
                self.assertTrue(all(ok for cases in found_checks.values() for ok, _ in cases), (case["id"], found_checks))

    def test_written_cases_cover_what_generation_misses(self):
        found = {case["id"]: case for case in store.cases("minutes")}
        self.assertEqual(len(found), 6)
        self.assertTrue(any(not c["target"]["actions"] and not c["target"]["decisions"] for c in found.values()))
        self.assertTrue(any(sum(a["owner"] is None for a in c["target"]["actions"]) >= 3 for c in found.values()))
        self.assertTrue(any({a["due"] is None for a in c["target"]["actions"]} == {True, False} for c in found.values()))
        self.assertEqual(len(store.cases("answer")), 4)
        self.assertEqual(sum(c["target"]["answer"] is None for c in store.cases("answer")), 2)
        self.assertTrue(any(len(c["truth"]["supporting"]) == 2 for c in store.cases("answer")))


if __name__ == "__main__":
    unittest.main()
