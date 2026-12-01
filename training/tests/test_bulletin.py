import io
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

from notitia_train import board, bulletin, evaluate, models, store
from notitia_train.config import load_config
from notitia_train.tasks import minutes

CONFIG = load_config("configs/prototype.toml")
ONLY_MINUTES = dict(CONFIG, run=dict(CONFIG["run"], tasks=["minutes"]))
MODULE = {"spec": "run:x", "label": "x", "kind": "adapter", "base": "Qwen/Qwen3-1.7B", "adapter": None}


def row(check_id, failed, cases, critical=True):
    return {"id": check_id, "label": check_id, "critical": critical, "passed": cases - failed, "cases": cases}


def resolve(spec, cfg, smoke=False):
    return dict(MODULE) if spec == "run:x" else models.resolve(spec, cfg, smoke)


class VerdictTest(unittest.TestCase):
    def test_not_ready_when_it_invents_more_than_the_best_reference(self):
        found = bulletin.verdict([row("no_invented_action", 2, 11)],
                                 [[row("no_invented_action", 3, 11)], [row("no_invented_action", 1, 11)]], None)
        self.assertEqual(found["state"], "pas_pret")
        self.assertEqual(found["reasons"], ["no_invented_action : 2 cas ratés sur 11 (meilleur gros modèle : 1 sur 11)"])

    def test_ready_at_the_level_of_the_best_reference(self):
        found = bulletin.verdict([row("no_invented_action", 1, 11)], [[row("no_invented_action", 1, 11)]], None)
        self.assertEqual(found, {"state": "pret", "reasons": []})

    def test_a_check_without_cases_and_a_non_critical_check_do_not_count(self):
        module = [row("trap_deja_fait", 0, 0), row("right_date", 6, 12, critical=False)]
        references = [[row("trap_deja_fait", 0, 0), row("right_date", 1, 12, critical=False)]]
        self.assertEqual(bulletin.verdict(module, references, None)["state"], "pret")

    def test_impossible_without_reference_and_not_ready_behind_the_champion(self):
        self.assertEqual(bulletin.verdict([row("no_invented_action", 0, 11)], [], None)["state"], "impossible")
        behind = bulletin.verdict([row("no_invented_action", 0, 11)], [[row("no_invented_action", 0, 11)]],
                                  {"shared": 11, "sure": 0.95, "label": "notitia-v1"})
        self.assertEqual(behind, {"state": "pas_pret", "reasons": ["Nettement moins bon que le champion (notitia-v1)"]})
        level = bulletin.verdict([row("no_invented_action", 0, 11)], [[row("no_invented_action", 0, 11)]],
                                 {"shared": 11, "sure": 0.6, "label": "notitia-v1"})
        self.assertEqual(level["state"], "pret")


class BuildTest(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        root = Path(self.folder.name)
        for patch in (mock.patch.object(board, "EVALS", root / "evals"),
                      mock.patch.object(board, "CHAMPIONS", root / "champions.json"),
                      mock.patch.object(bulletin, "REPORTS", root / "reports"),
                      mock.patch.object(bulletin, "resolve", resolve)):
            patch.start()
            self.addCleanup(patch.stop)
        self.addCleanup(self.folder.cleanup)

    def mark(self, spec, kind, writer):
        found = store.split(store.examples("minutes"), CONFIG["data"]["test_ratio"])[1]
        model = {"spec": spec, "label": spec, "kind": kind, "base": "Qwen/Qwen3-1.7B"}
        with redirect_stdout(io.StringIO()):
            board.save(evaluate.mark(model, minutes, found, writer, 0, 1, cases=store.cases("minutes")))

    def writers(self):
        everything = store.split(store.examples("minutes"), CONFIG["data"]["test_ratio"])[1] + store.cases("minutes")
        replies = {minutes.user_prompt(e["input"]): minutes.target_text(e["target"]) for e in everything}

        def perfect(system, user, limit):
            time.sleep(0.001)
            return replies[user]

        def guessing(system, user, limit):
            # Puts a name on every task nobody was named for.
            return replies[user].replace("| - |", "| Paul |")
        return perfect, guessing

    def test_a_bulletin_from_marks_saved_before_this_work_is_stale_not_broken(self):
        board.save({"model": "run:x", "label": "x", "kind": "adapter", "task": "minutes", "fingerprint": "abc",
                    "count": 1, "when": "2026-11-13 10:00:00", "metrics": {"score": 0.5},
                    "examples": [{"id": "minutes-sample-1", "reply": "", "score": {"score": 0.5}}]})
        found = bulletin.build("run:x", CONFIG)
        self.assertEqual([post["task"] for post in found["posts"]], ["minutes", "answer"])
        self.assertTrue(all(post["stale"] for post in found["posts"]))
        self.assertEqual(found["verdict"]["state"], "impossible")

    def test_a_module_that_names_anonymous_volunteers_is_not_ready(self):
        perfect, guessing = self.writers()
        self.mark("run:x", "adapter", guessing)
        self.mark("base:Qwen/Qwen3-1.7B", "base", perfect)
        self.mark("gateway:notitia-smart", "gateway", perfect)
        found = bulletin.build("run:x", ONLY_MINUTES)
        post = found["posts"][0]
        self.assertFalse(post["stale"])
        self.assertEqual(found["verdict"]["state"], "pas_pret")
        self.assertTrue(any(reason.startswith("Un volontaire anonyme n'a pas de responsable : ")
                            for reason in post["verdict"]["reasons"]))
        # The module's own reasons say which job of the app they come from.
        self.assertTrue(all(reason.startswith("Compte rendu : ") for reason in found["verdict"]["reasons"]))
        self.assertEqual([s["model"] for s in post["scores"]], ["run:x", "base:Qwen/Qwen3-1.7B", "gateway:notitia-smart"])
        first = post["checks"][0]
        self.assertTrue(first["critical"] and first["passed"] < first["cases"])
        self.assertEqual(first["best_reference"]["failed"], 0)
        self.assertEqual(len(post["cases"]), 6)
        self.assertTrue(any(not case["passed"] for case in post["cases"]))
        self.assertTrue(post["cases"][0]["case"])
        self.assertIn("responsables_faux", [c["id"] for c in post["categories"]])
        self.assertTrue(0 < len(post["worst"]) <= 3)
        self.assertIn("Paul", post["worst"][0]["reply"])
        self.assertGreater(found["words_per_second"], 0)

    def test_a_module_as_careful_as_the_references_is_ready_and_its_report_is_written(self):
        perfect, _ = self.writers()
        self.mark("run:x", "adapter", perfect)
        self.mark("gateway:notitia-smart", "gateway", perfect)
        found = bulletin.build("run:x", ONLY_MINUTES)
        self.assertEqual(found["verdict"], {"state": "pret", "reasons": []})
        self.assertEqual(found["posts"][0]["worst"], [])
        with redirect_stdout(io.StringIO()) as printed:
            bulletin.main(["--model", "run:x", "--config", "configs/prototype.toml", "--task", "minutes"])
        written = list((Path(self.folder.name) / "reports").glob("bulletin-run-x-*.md"))
        self.assertEqual(len(written), 1)
        text = written[0].read_text(encoding="utf-8")
        self.assertIn("Prêt pour l'app", text)
        self.assertIn("N'invente aucune action", text)
        self.assertIn("Prêt pour l'app", printed.getvalue())


if __name__ == "__main__":
    unittest.main()
