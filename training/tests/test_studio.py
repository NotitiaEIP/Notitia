import json
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

from notitia_train import board, jobs, store, studio
from notitia_train.config import load_config
from notitia_train.tasks import minutes


class FakeRunner:
    def __init__(self):
        self.submitted = []

    def submit(self, title, argv, lane="heavy", files=None, after=None):
        self.submitted.append((title, argv, lane, files, after))
        return {"id": f"job-{len(self.submitted)}", "title": title, "argv": argv, "after": after}

    def jobs(self):
        return []


class WorkshopTest(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        root = Path(self.folder.name)
        (root / "configs").mkdir()
        (root / "configs" / "prototype.toml").write_text(
            Path("configs/prototype.toml").read_text(encoding="utf-8"), encoding="utf-8")
        for patch in (mock.patch.object(store, "DATA", root / "data"), mock.patch.object(store, "PRIVATE", root / "data" / "private"),
                      mock.patch.object(studio, "CONFIGS", root / "configs"), mock.patch.object(studio, "ROOT", root),
                      mock.patch.object(studio, "Runner", FakeRunner), mock.patch.object(studio, "machine", lambda: {"gpu": None, "vram": 0}),
                      mock.patch.object(studio, "runs", lambda: [])):
            patch.start()
            self.addCleanup(patch.stop)
        self.addCleanup(self.folder.cleanup)
        self.workshop = studio.Workshop()

    def test_an_example_from_elsewhere_waits_for_its_reference_then_is_the_teams(self):
        added = self.workshop.add({"task": "minutes", "text": "Karim : Bon, on valide le devis de mille euros pour le site.",
                                   "day": "2026-11-14"})
        self.assertEqual((added["added"], added["status"]), (True, "unlabeled"))
        self.assertFalse(self.workshop.add({"task": "minutes", "text": "Karim : Bon, on valide le devis de mille euros pour le site."})["added"])
        listed = self.workshop.examples({"task": "minutes", "status": "unlabeled"})
        self.assertEqual([item["id"] for item in listed["items"]], [added["id"]])

        decided = "SUMMARY: Le devis est validé.\nDECISION: Le devis de mille euros est validé."
        said = minutes.timer(self.workshop.example({"task": "minutes", "id": added["id"]})["example"]["input"]["lines"][0]["at"])
        # A decision that does not name the time of its line is one the app would drop.
        for reference in ("Le devis est validé.", f"{decided}\nACTION: -"):
            with self.assertRaises(studio.Refused, msg=reference):
                self.workshop.review({"task": "minutes", "id": added["id"], "action": "correct", "reference": reference})
        kept = self.workshop.review({"task": "minutes", "id": added["id"], "action": "correct",
                                     "reference": f"{decided} | {said}\nACTION: -"})
        self.assertEqual((kept["example"]["status"], kept["example"]["origin"]), ("ok", "team"))
        shown = self.workshop.example({"task": "minutes", "id": added["id"]})
        self.assertIn("[00:0", shown["prompt"])
        self.assertTrue(shown["reference"].startswith("SUMMARY: Le devis est validé."))
        self.assertEqual(self.workshop.review({"task": "minutes", "id": added["id"], "action": "reject"})["example"]["status"], "rejected")

    def test_what_must_not_enter_is_refused_with_its_reason(self):
        for body in ({"task": "embed", "text": "x"}, {"task": "minutes", "text": "  "},
                     {"task": "minutes", "text": "Paul : une vraie réunion.", "origin": "consented"},
                     {"task": "minutes", "text": "Paul : un corpus.", "origin": "public"},
                     {"task": "minutes", "text": "Paul : un jeu.", "set": "sample"},
                     {"task": "answer", "text": "Une question sans passage ?"}):
            with self.assertRaises(studio.Refused, msg=body):
                self.workshop.add(body)
        real = self.workshop.add({"task": "minutes", "text": "Paul : une vraie réunion.", "origin": "consented",
                                  "consent": "accord-2026-11-14.pdf"})
        self.assertTrue((store.PRIVATE / "minutes" / "imported.jsonl").exists())
        self.assertTrue(real["added"])

    def test_the_page_only_starts_commands_of_the_kit(self):
        start = self.workshop.start
        start({"kind": "generate", "task": "answer", "n": "40", "seed": 2})
        title, argv, lane, _, _ = self.workshop.runner.submitted[-1]
        self.assertEqual(argv, ["generate", "--task", "answer", "--n", "40", "--seed", "2", "--config", "configs/prototype.toml"])
        self.assertEqual(lane, "light")
        start({"kind": "train", "smoke": True, "cpu": False, "test_after": False})
        self.assertEqual(self.workshop.runner.submitted[-1][1], ["train", "--config", "configs/prototype.toml", "--smoke"])
        start({"kind": "evaluate", "models": ["base:Qwen/Qwen3-1.7B", "gateway:notitia-smart"], "tasks": ["minutes"], "limit": 5})
        self.assertEqual(self.workshop.runner.submitted[-1][1][3:], [
            "--model", "base:Qwen/Qwen3-1.7B", "--model", "gateway:notitia-smart", "--task", "minutes", "--limit", "5"])
        start({"kind": "try", "task": "minutes", "text": "Karim : bonjour.", "day": "2026-11-14", "models": ["base:Qwen/Qwen3-1.7B"]})
        _, argv, lane, files, _ = self.workshop.runner.submitted[-1]
        self.assertEqual((argv[1], lane, files), ("@input.txt", "heavy", {"input.txt": "Karim : bonjour."}))
        for body in ({"kind": "shell"}, {"kind": "generate", "task": "minutes", "n": "beaucoup"}, {"kind": "generate", "task": "minutes", "n": 0},
                     {"kind": "evaluate", "models": ["adapter:C:/Windows"]}, {"kind": "evaluate", "models": []},
                     {"kind": "try", "task": "minutes", "text": "", "models": ["base:Qwen/Qwen3-1.7B"]},
                     {"kind": "check", "config": "../.env"}, {"kind": "check", "config": "configs/missing.toml"}):
            with self.assertRaises(studio.Refused, msg=body):
                start(body)

    def test_a_recipe_is_a_file_the_commands_read(self):
        saved = self.workshop.recipe({"name": "notitia-v2", "tasks": ["minutes"], "base": "Qwen/Qwen3.5-2B", "epochs": 3,
                                      "learning_rate": "1e-4", "r": 8})
        cfg = load_config(studio.ROOT / saved["path"])
        self.assertEqual((cfg["run"], cfg["model"]["base"], cfg["train"]["epochs"], cfg["train"]["learning_rate"], cfg["lora"]),
                         ({"name": "notitia-v2", "tasks": ["minutes"]}, "Qwen/Qwen3.5-2B", 3, 1e-4, {"r": 8, "alpha": 16, "dropout": 0.05}))
        self.assertEqual(cfg["teacher"], load_config("configs/prototype.toml")["teacher"])
        self.assertEqual(self.workshop.state({"config": saved["path"]})["config"]["run"]["name"], "notitia-v2")
        for body in ({"name": "Mauvais Nom", "tasks": ["minutes"], "base": "Qwen/Qwen3-1.7B"},
                     {"name": "sans-poste", "tasks": [], "base": "Qwen/Qwen3-1.7B"},
                     {"name": "base-fausse", "tasks": ["minutes"], "base": "C:/modele"},
                     {"name": "trop-vite", "tasks": ["minutes"], "base": "Qwen/Qwen3-1.7B", "learning_rate": "3"}):
            with self.assertRaises(studio.Refused, msg=body):
                self.workshop.recipe(body)

    def test_the_state_tells_each_post(self):
        state = self.workshop.state({})
        self.assertEqual([post["name"] for post in state["posts"]], ["minutes", "answer"])
        self.assertTrue(all(post["contract"] in ("same", "unknown") for post in state["posts"]))
        self.assertEqual(state["posts"][0]["counts"]["total"], 0)
        self.assertEqual([model["kind"] for model in state["models"]], ["base", "gateway", "gateway"])

    def test_training_chains_its_marks_and_its_report_unless_told_not_to(self):
        submitted = self.workshop.runner.submitted
        started = self.workshop.start({"kind": "train"})
        self.assertEqual([s[1][0] for s in submitted], ["train", "evaluate", "bulletin"])
        self.assertEqual(submitted[1][1], ["evaluate", "--config", "configs/prototype.toml", "--model", "run:notitia-proto",
                                           "--model", "base", "--references"])
        self.assertEqual(submitted[2][1], ["bulletin", "--config", "configs/prototype.toml", "--model", "run:notitia-proto"])
        self.assertEqual([s[4] for s in submitted], [None, "job-1", "job-2"])
        self.assertEqual((started["job"]["id"], started["chain"]), ("job-1", ["job-1", "job-2", "job-3"]))
        submitted.clear()
        self.workshop.start({"kind": "train", "smoke": True})
        # The smoke chain stays on this computer: no reference, no report, nothing on the leaderboard.
        self.assertEqual([s[1] for s in submitted], [["train", "--config", "configs/prototype.toml", "--smoke"],
                                                     ["evaluate", "--config", "configs/prototype.toml", "--smoke"]])
        submitted.clear()
        self.workshop.start({"kind": "train", "test_after": False})
        self.assertEqual(len(submitted), 1)

    def test_marks_to_take_again_bring_the_references(self):
        self.workshop.start({"kind": "evaluate", "models": ["gateway:notitia-fast"], "tasks": ["minutes"], "references": True})
        self.assertEqual(self.workshop.runner.submitted[-1][1][-1], "--references")

    def test_new_data_can_be_targeted_and_kept_for_the_test(self):
        self.workshop.start({"kind": "generate", "task": "minutes", "n": 10, "focus": "dates", "for_test": True})
        argv = self.workshop.runner.submitted[-1][1]
        self.assertEqual(argv[argv.index("--focus") + 1], "dates")
        self.assertIn("--for-test", argv)
        self.assertNotIn("--seed", argv)
        with self.assertRaises(studio.Refused):
            self.workshop.start({"kind": "generate", "task": "minutes", "n": 10, "focus": "inconnu"})
        post = self.workshop.state({})["posts"][0]
        self.assertEqual((post["focus"]["dates"], post["cost_per_example"]), ("Échéances précises", 0.0009))
        self.assertTrue(self.workshop.state({})["config"]["evaluation"]["after_training"])

    def test_the_marks_of_a_model_hold_its_tests_and_its_errors(self):
        record = {"model": "base:x", "label": "x", "kind": "base", "task": "minutes", "fingerprint": "abc", "count": 1,
                  "when": "2026-11-27 10:00:00", "seconds": 3, "metrics": {"score": 0.5}, "checks_version": 1,
                  "examples": [{"id": "e1", "reply": "", "score": {"score": 0.5},
                                "checks": {"anonymous_owner": [[False, "a écrit Paul"]]}, "categories": {"responsables_faux": 1}}],
                  "cases": [{"id": "c1", "reply": "", "score": {"score": 1.0}, "checks": {"app_format": [[True, ""]]},
                             "categories": {}}]}
        with mock.patch.object(board, "EVALS", Path(self.folder.name) / "evals"):
            board.save(record)
            found = self.workshop.marks({"task": "minutes", "model": "base:x"})
        row = next(r for r in found["checks"] if r["id"] == "anonymous_owner")
        self.assertEqual((row["passed"], row["cases"], row["failures"]), (0, 1, [{"example": "e1", "reason": "a écrit Paul"}]))
        self.assertEqual([c["id"] for c in found["cases"]], ["c1"])
        self.assertEqual(found["categories"][0]["focus"], "anonymes")
        self.assertTrue(found["record"]["has_checks"])

    def test_the_report_of_a_model_says_why_it_cannot_judge_yet(self):
        with mock.patch.object(board, "EVALS", Path(self.folder.name) / "evals"):
            found = self.workshop.bulletin({"model": "gateway:notitia-fast"})
        self.assertEqual((found["label"], found["verdict"]["state"]), ("Passerelle notitia-fast", "impossible"))
        self.assertTrue(all(post["stale"] for post in found["posts"]))
        self.assertIn("bulletin", studio.GET)
        with self.assertRaises(studio.Refused):
            self.workshop.bulletin({})


def wait(runner, job_id):
    for _ in range(300):
        found = runner.job(job_id)
        if found["status"] not in jobs.ACTIVE:
            return found
        time.sleep(0.1)
    return found


class JobsTest(unittest.TestCase):
    def test_a_chained_job_waits_for_its_step_and_is_cancelled_when_that_step_fails(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(jobs, "JOBS", Path(tmp)):
            runner = jobs.Runner()
            ahead = runner.submit("Aide", ["bulletin", "--help"], "light")
            failing = runner.submit("Échoue", ["help"], "light")
            after_good = runner.submit("Après l'aide", ["generate", "--help"], "light", after=ahead["id"])
            after_bad = runner.submit("Après l'échec", ["check"], "light", after=failing["id"])
            last = runner.submit("Encore après", ["check"], "light", after=after_bad["id"])
            self.assertEqual([j["status"] for j in (after_good, after_bad, last)], ["waiting"] * 3)
            self.assertEqual(wait(runner, after_good["id"])["status"], "done")
            self.assertEqual(wait(runner, failing["id"])["status"], "failed")
            for job in (after_bad, last):
                found = wait(runner, job["id"])
                self.assertEqual((found["status"], found["reason"]), ("cancelled", "l'étape précédente n'a pas abouti"))

    def test_a_waiting_job_is_cancelled_with_what_follows_it(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(jobs, "JOBS", Path(tmp)):
            runner = jobs.Runner()
            ahead = runner.submit("Aide", ["bulletin", "--help"], "light")
            waiting = runner.submit("Après", ["check"], "light", after=ahead["id"])
            last = runner.submit("Encore après", ["check"], "light", after=waiting["id"])
            self.assertEqual(runner.cancel(waiting["id"])["status"], "cancelled")
            self.assertEqual(wait(runner, last["id"])["status"], "cancelled")
            self.assertEqual(wait(runner, ahead["id"])["status"], "done")
            # A workshop closed while a job waited: nothing will start it any more.
            orphan = Path(tmp) / "orphan"
            orphan.mkdir()
            jobs._write(orphan / "job.json", {"id": "orphan", "status": "waiting", "after": "gone"})
            self.assertEqual(jobs.Runner().job("orphan")["status"], "interrupted")

    def test_history_and_the_out_of_memory_hint(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(jobs, "JOBS", Path(tmp)):
            folder = Path(tmp, "train-1")
            folder.mkdir()
            jobs._write(folder / "job.json", {"id": "train-1", "status": "failed"})
            jobs.history(step=1, total=2, loss=2.0)
            with mock.patch.dict("os.environ", {jobs.JOB_DIR_VARIABLE: str(folder)}):
                jobs.history(step=5, total=10, loss=1.2)
                jobs.history(step=10, total=10, loss=0.8)
            (folder / "log.txt").write_text("RuntimeError: CUDA out of memory. Tried to allocate 2 GiB", encoding="utf-8")
            found = jobs.Runner().job("train-1")
            self.assertEqual([(p["step"], p["loss"]) for p in found["history"]], [(5, 1.2), (10, 0.8)])
            self.assertTrue(all(p["at"] > 0 for p in found["history"]))
            self.assertEqual(found["hint"], jobs.OOM_HINT)
            (folder / "log.txt").write_text("tout va bien", encoding="utf-8")
            self.assertIsNone(jobs.Runner().job("train-1")["hint"])

    def test_a_progress_point_of_training(self):
        from notitia_train import train
        self.assertEqual(train.progress_point(10, 40, {"loss": 1.23456, "epoch": 0.5, "learning_rate": 2e-4}),
                         {"step": 10, "total": 40, "loss": 1.2346, "epoch": 0.5, "learning_rate": 2e-4,
                          "memory_used": None, "memory_total": None})
        self.assertEqual(train.progress_point(1, 2, {"loss": 1.0}, (31.04, 47.99))["memory_used"], 31.0)

    def test_a_progress_bar_that_redraws_itself_keeps_one_line(self):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "log.txt").write_bytes("Début\n\n 10%|#\r 50%|#####\r100%|##########\nFin\n".encode("utf-8"))
            self.assertEqual(jobs.log_tail(Path(tmp)), "Début\n100%|##########\nFin")
            self.assertEqual(jobs.log_tail(Path(tmp, "missing")), "")

    def test_progress_is_only_written_for_the_workshop(self):
        with tempfile.TemporaryDirectory() as tmp:
            jobs.report(1, 2)
            with mock.patch.dict("os.environ", {jobs.JOB_DIR_VARIABLE: tmp}):
                jobs.report(3, 10, loss=1.5)
                jobs.result({"answers": []})
            self.assertEqual(json.loads(Path(tmp, "progress.json").read_text(encoding="utf-8")), {"done": 3, "total": 10, "loss": 1.5})
            self.assertEqual(json.loads(Path(tmp, "result.json").read_text(encoding="utf-8")), {"answers": []})

    def test_a_job_runs_a_command_of_the_kit_and_keeps_its_log(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(jobs, "JOBS", Path(tmp)):
            runner = jobs.Runner()
            job = runner.submit("Liste des commandes", ["help"], "light")
            self.assertEqual((job["status"], job["command"]), ("queued", "run help"))
            for _ in range(200):
                found = runner.job(job["id"])
                if found["status"] not in jobs.ACTIVE:
                    break
                __import__("time").sleep(0.1)
            # « run help » is not a command: the kit lists the real ones and fails.
            self.assertEqual((found["status"], found["code"]), ("failed", 1))
            self.assertIn("run <commande>", found["log"])
            self.assertEqual(runner.cancel(job["id"])["status"], "failed")
            self.assertFalse(jobs.alive(found["pid"]))
            self.assertIsNone(runner.job("unknown"))


if __name__ == "__main__":
    unittest.main()
