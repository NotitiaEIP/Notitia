import io
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from notitia_train import generate, store
from notitia_train import config
from notitia_train.config import load_config, load_env
from notitia_train.tasks import TASKS, minutes

CONFIG = load_config("configs/prototype.toml")


def example(number, status="ok", **fields):
    return {"id": f"minutes-test-{number}", "task": "minutes", "origin": "synthetic", "status": status,
            "input": {"day": "2026-11-06", "lines": [{"at": 1, "text": f"Réunion numéro {number}."}]},
            "target": {"summary": "Point.", "decisions": [], "actions": []}, **fields}


class StoreTest(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        root = Path(self.folder.name)
        patches = [mock.patch.object(store, "DATA", root), mock.patch.object(store, "PRIVATE", root / "private")]
        for patch in patches:
            patch.start()
            self.addCleanup(patch.stop)
        self.addCleanup(self.folder.cleanup)

    def test_examples_are_added_once_and_read_by_status(self):
        self.assertEqual(store.add("minutes", "synthetic", [example(1), example(2, "review")]), 2)
        self.assertEqual(store.add("minutes", "other", [example(1), example(3)]), 1)
        self.assertEqual([e["id"] for e in store.examples("minutes")], ["minutes-test-3", "minutes-test-1"])
        self.assertEqual(len(store.examples("minutes", statuses=None)), 3)
        self.assertEqual(store.examples("minutes")[1]["set"], "synthetic")
        self.assertEqual(store.examples("answer"), [])

    def test_cases_stay_out_of_the_data_and_on_the_test_side(self):
        store.add("minutes", "synthetic", [example(1)])
        case = dict(example(9), id="minutes-case-1", origin="team", case="Réunion vide")
        (store.DATA / "minutes" / "cases.jsonl").write_text(json.dumps(case) + "\n", encoding="utf-8")
        self.assertEqual([e["id"] for e in store.examples("minutes")], ["minutes-test-1"])
        self.assertEqual([e["id"] for e in store.cases("minutes")], ["minutes-case-1"])
        self.assertEqual(store.side(store.cases("minutes")[0], 0.1), "test")
        self.assertEqual(store.get("minutes", "minutes-case-1")["case"], "Réunion vide")
        self.assertEqual(store.add("minutes", "synthetic", [case]), 0)

    def test_example_ids_and_the_next_seed(self):
        self.assertEqual(generate.example_id("minutes", 3, 7), "minutes-syn-3-00007")
        self.assertEqual(generate.example_id("minutes", 3, 7, "pieges:deja_fait", True),
                         "minutes-syn-3-pieges_deja_fait-test-00007")
        self.assertEqual(generate.example_id("answer", 2, 0, for_test=True), "answer-syn-2-test-00000")
        self.assertEqual(generate.next_seed("minutes"), 1)
        store.add("minutes", "synthetic", [dict(example(1), id="minutes-syn-4-dates-00000"),
                                           dict(example(2), id="minutes-syn-2-00001")])
        self.assertEqual(generate.next_seed("minutes"), 5)

    def test_questions_never_come_from_a_real_meeting_and_follow_their_meeting(self):
        test_side = next(n for n in range(100) if store.side(example(n), 0.5) == "test")
        train_side = next(n for n in range(100) if store.side(example(n), 0.5) == "train")
        real = dict(example(200), origin="consented", consent="accord-1")
        store.add("minutes", "synthetic", [example(test_side), example(train_side)])
        store.add("minutes", "campus", [real])
        found = generate.corpus(0.5)["minutes"]
        self.assertEqual({m["id"] for m in found}, {f"minutes-test-{test_side}", f"minutes-test-{train_side}"})
        self.assertEqual([m["id"] for m in generate.corpus(0.5, for_test=True)["minutes"]], [f"minutes-test-{test_side}"])
        question = {"id": "answer-syn-1-00000", "meta": {"meeting": f"minutes-test-{test_side}"}}
        done = generate.finish("answer", dict(question), found, 0.5, 1, 0)
        self.assertEqual((done["id"], done["split"]), ("answer-syn-1-00000", "test"))
        done = generate.finish("minutes", {"id": "minutes-syn-1-00000"}, found, 0.5, 1, 0, focus="dates", for_test=True)
        self.assertEqual((done["id"], done["split"]), ("minutes-syn-1-dates-test-00000", "test"))
        self.assertNotIn("split", generate.finish("minutes", {"id": "x"}, found, 0.5, 1, 0))

    def test_a_review_changes_an_example_in_place(self):
        store.add("minutes", "synthetic", [example(1, "review"), example(2)])
        changed = store.update("minutes", "minutes-test-1", status="ok", origin="team")
        self.assertEqual((changed["status"], changed["origin"]), ("ok", "team"))
        self.assertEqual(len(store.examples("minutes")), 2)
        self.assertIsNone(store.update("minutes", "unknown", status="ok"))
        with self.assertRaises(ValueError):
            store.update("minutes", "minutes-test-2", status="done")

    def test_a_real_meeting_needs_consent_and_stays_out_of_git(self):
        real = example(1, origin="consented")
        with self.assertRaises(ValueError):
            store.add("minutes", "campus", [real])
        store.add("minutes", "campus", [dict(real, consent="accord-2026-11-12.pdf")])
        self.assertTrue((store.PRIVATE / "minutes" / "campus.jsonl").exists())
        self.assertFalse((store.DATA / "minutes" / "campus.jsonl").exists())
        self.assertEqual(len(store.examples("minutes")), 1)
        with self.assertRaises(ValueError):
            store.add("minutes", "corpus", [example(2, origin="public")])
        with self.assertRaises(ValueError):
            store.add("minutes", "bare", [dict(example(3), target=None)])

    def test_split_is_stable_and_a_question_follows_its_meeting(self):
        found = [{"id": f"minutes-syn-1-{i:05d}"} for i in range(500)]
        train, test = store.split(found, 0.1)
        self.assertEqual(len(train) + len(test), 500)
        self.assertTrue(30 < len(test) < 75)
        self.assertEqual(test, store.split(list(reversed(found)), 0.1)[1][::-1])
        held_out = test[0]["id"]
        question = {"id": "answer-syn-1-00000", "meta": {"meeting": held_out}}
        self.assertEqual(store.side(question, 0.1), "test")
        self.assertEqual(store.side(dict(question, split="train"), 0.1), "train")
        self.assertTrue(all(store.split([{"id": "a"}, {"id": "b"}, {"id": "c"}], 0.1)))

    def test_fingerprint_names_a_set_of_examples(self):
        one, two = example(1), example(2)
        self.assertEqual(store.fingerprint([one, two]), store.fingerprint([two, one]))
        self.assertNotEqual(store.fingerprint([one]), store.fingerprint([one, two]))
        edited = json.loads(json.dumps(one))
        edited["target"]["summary"] = "Autre résumé."
        self.assertNotEqual(store.fingerprint([one]), store.fingerprint([edited]))

    def test_counts(self):
        store.add("minutes", "synthetic", [example(n) for n in range(40)] + [example(99, "review")])
        counts = store.counts("minutes", 0.1)
        self.assertEqual((counts["total"], counts["train"] + counts["test"], counts["status"]["review"]), (41, 40, 1))
        self.assertEqual(counts["origin"], {"synthetic": 40})


def record(model, scores, task="minutes", kind="adapter"):
    return {"model": model, "label": model, "kind": kind, "base": "Qwen/Qwen3-1.7B", "task": task,
            "fingerprint": "abc", "count": len(scores), "when": f"2026-11-13 10:00:{len(scores):02d}",
            "metrics": {"score": sum(scores) / len(scores)},
            "examples": [{"id": f"e{i}", "score": {"score": s}} for i, s in enumerate(scores)]}


class ConfigTest(unittest.TestCase):
    def test_the_prototype_trains_known_tasks(self):
        self.assertTrue(set(CONFIG["run"]["tasks"]) <= set(TASKS))
        self.assertEqual(set(CONFIG["teacher"]), {"model", "verifier"})

    def test_load_env_keeps_existing_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / ".env"
            path.write_text("# comment\nNT_TEST_A=1\nNT_TEST_B=\"deux\"\nNT_TEST_EMPTY=\n", encoding="utf-8")
            os.environ["NT_TEST_A"] = "déjà là"
            load_env(path)
            self.assertEqual(os.environ["NT_TEST_A"], "déjà là")
            self.assertEqual(os.environ["NT_TEST_B"], "deux")
            self.assertNotIn("NT_TEST_EMPTY", os.environ)

    def test_the_training_key_is_preferred_to_the_app_gateway(self):
        app = {"AI_BASE_URL": "https://passerelle.example/", "AI_API_KEY": "clé-app"}
        with mock.patch.dict(os.environ, {**app, "AI_API_KEY_TRAINING": "clé-entraînement"}):
            found = config.api_settings()
            self.assertEqual((found["name"], found["url"], found["key"]), ("DeepInfra", config.TRAINING_URL, "clé-entraînement"))
            self.assertEqual(found["models"]["notitia-smart"], "deepseek-ai/DeepSeek-V4-Flash")
            # « run serve » stands in for the app: it keeps forwarding to the app's own gateway.
            self.assertEqual(config.gateway_settings(), ("https://passerelle.example/", "clé-app"))
        with mock.patch.dict(os.environ, app), mock.patch.object(config, "APP_GATEWAY_FILE", Path("missing.json")):
            os.environ.pop("AI_API_KEY_TRAINING", None)
            found = config.api_settings()
            self.assertEqual((found["url"], found["key"], found["models"]), ("https://passerelle.example/v1", "clé-app", {}))


class GatewayTest(unittest.TestCase):
    def test_a_name_of_the_kit_becomes_the_provider_s_model_and_its_cost_is_counted(self):
        from notitia_train import gateway
        settings = {"name": "DeepInfra", "url": "https://api.example/v1/openai", "key": "clé",
                    "models": {"notitia-fast": "mistralai/Mistral-Small"}}
        sent = []

        def request(path, payload=None, timeout=60):
            sent.append((path, payload))
            if path == "/models":
                return {"data": [{"id": "mistralai/Mistral-Small"}, {"id": "other/model"}]}
            return {"choices": [{"message": {"content": "Bonjour"}}], "usage": {"estimated_cost": 0.25}}
        with mock.patch.object(gateway, "api_settings", lambda: settings):
            client = gateway.Gateway()
        with mock.patch.object(client, "_request", side_effect=request):
            self.assertEqual(client.chat("notitia-fast", []), "Bonjour")
            self.assertEqual(client.chat("notitia-fast", []), "Bonjour")
            available = client.models()
        self.assertEqual(sent[0], ("/chat/completions", {"model": "mistralai/Mistral-Small", "messages": [],
                                                          "temperature": 0.7, "max_tokens": 4000}))
        self.assertEqual(client.cost, 0.5)
        self.assertIn("notitia-fast", available)
        self.assertNotIn("notitia-smart", available)

    def test_a_rate_limit_is_waited_out_and_a_spent_budget_is_not(self):
        import io
        import urllib.error
        from notitia_train import gateway

        def refusal(code):
            return urllib.error.HTTPError("url", code, "refusé", {}, io.BytesIO(b"{}"))

        reply = {"choices": [{"message": {"content": "<think>…</think>Bonjour"}}]}
        settings = {"name": "passerelle Notitia", "url": "http://passerelle/v1", "key": "clé", "models": {}}
        with mock.patch.object(gateway, "api_settings", lambda: settings), \
                mock.patch.object(gateway.time, "sleep") as sleep:
            client = gateway.Gateway()
            with mock.patch.object(client, "_request", side_effect=[refusal(429), refusal(429), reply]):
                self.assertEqual(client.chat("notitia-smart", []), "Bonjour")
            self.assertEqual([c.args[0] for c in sleep.call_args_list], [gateway.THROTTLE_SECONDS] * 2)
            with mock.patch.object(client, "_request", side_effect=[refusal(400)]):
                with self.assertRaises(gateway.GatewayError):
                    client.chat("notitia-smart", [])
            with mock.patch.object(client, "_request", side_effect=[refusal(429)] * (gateway.THROTTLE_WAITS + 1)):
                with self.assertRaises(gateway.GatewayError):
                    client.chat("notitia-smart", [])


class ResumeTest(unittest.TestCase):
    @staticmethod
    def checkpoint(path, step):
        path.mkdir(parents=True)
        (path / "trainer_state.json").write_text(f'{{"global_step": {step}}}', encoding="utf-8")

    def test_picks_most_advanced_checkpoint(self):
        from notitia_train.hub import resume_point
        with tempfile.TemporaryDirectory() as tmp:
            self.checkpoint(Path(tmp, "checkpoints", "checkpoint-25"), 25)
            self.checkpoint(Path(tmp, "checkpoints", "checkpoint-50"), 50)
            self.checkpoint(Path(tmp, "hub", "last-checkpoint"), 75)
            best = resume_point(Path(tmp, "checkpoints"), Path(tmp, "hub"), None, None)
            self.assertEqual(best.name, "last-checkpoint")
            self.assertIsNone(resume_point(Path(tmp, "nothing"), Path(tmp, "nowhere"), None, None))

    def test_the_trained_module_is_the_finished_run_then_the_repo_then_a_checkpoint(self):
        from notitia_train.hub import trained_adapter
        with tempfile.TemporaryDirectory() as tmp:
            self.assertIsNone(trained_adapter(tmp, None))
            for step in (25, 44):
                self.checkpoint(Path(tmp, "checkpoints", f"checkpoint-{step}"), step)
            self.assertEqual(Path(trained_adapter(tmp, None)).name, "checkpoint-44")
            self.assertEqual(trained_adapter(tmp, "equipe/cr"), "equipe/cr")
            Path(tmp, "final").mkdir()
            self.assertEqual(Path(trained_adapter(tmp, "equipe/cr")).name, "final")


class UnpackTest(unittest.TestCase):
    def test_rejects_a_zip_that_writes_elsewhere(self):
        import zipfile
        from notitia_train import unpack
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp, "piege.zip")
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr("checkpoint-5/../../evil.txt", "x")
            with self.assertRaises(SystemExit):
                unpack.main([str(archive)])
            self.assertFalse(Path(tmp, "evil.txt").exists())


class TrainingPairsTest(unittest.TestCase):
    def test_a_pair_is_the_apps_prompt_then_the_reference(self):
        from notitia_train.train import training_pairs

        class FakeTokenizer:
            def apply_chat_template(self, messages, tokenize, enable_thinking):
                return "".join(f"<|{m['role']}|>{m['content']}<|end|>\n" for m in messages)

        sample = store.examples("minutes", sample=True)[0]
        pair = training_pairs(FakeTokenizer(), minutes, [sample])[0]
        self.assertTrue(pair["prompt"].startswith("<|system|>" + minutes.SYSTEM))
        self.assertTrue(pair["prompt"].endswith("<|assistant|>"))
        self.assertIn("[00:03] Bon, on commence.", pair["prompt"])
        self.assertEqual(pair["completion"], minutes.target_text(sample["target"]) + "<|end|>")


if __name__ == "__main__":
    unittest.main()
