import importlib
import io
import json
import os
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

from notitia_train import board, evaluate, generate, models, store
from notitia_train import config
from notitia_train.config import load_config, load_env
from notitia_train.gateway import GatewayError
from notitia_train.tasks import TASKS, answer, checks, minutes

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


class BoardTest(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        root = Path(self.folder.name)
        for patch in (mock.patch.object(board, "EVALS", root / "evals"),
                      mock.patch.object(board, "CHAMPIONS", root / "registry" / "champions.json")):
            patch.start()
            self.addCleanup(patch.stop)
        self.addCleanup(self.folder.cleanup)

    def test_a_clear_lead_is_sure_and_a_small_one_is_not(self):
        steady = [0.5] * 20
        clear = board.compare(record("new", [0.9] * 20), record("old", steady))
        self.assertEqual((clear["shared"], round(clear["gap"], 2), clear["sure"]), (20, 0.4, 1.0))
        mixed = board.compare(record("new", [1.0, 0.0] * 10), record("old", steady))
        self.assertLess(mixed["sure"], board.SURE_ENOUGH)
        self.assertEqual(board.compare(record("new", [1.0]), {"examples": []}), {"shared": 0})

    def test_a_model_is_promoted_only_when_it_beats_the_champion(self):
        board.save(record("run:old", [0.5] * 20))
        self.assertEqual(board.promote("minutes", "run:unknown")[0], False)
        self.assertTrue(board.promote("minutes", "run:old")[0])
        board.save(record("run:same", [0.5] * 20))
        done, why = board.promote("minutes", "run:same")
        self.assertFalse(done)
        self.assertIn("pas assez sûr", why)
        board.save(record("run:better", [0.8] * 20))
        self.assertTrue(board.promote("minutes", "run:better")[0])
        champion = board.champions()["minutes"]
        self.assertEqual((champion["model"], champion["version"]), ("run:better", 2))
        board.save(record("gateway:notitia-smart", [1.0] * 20, kind="gateway"))
        self.assertFalse(board.promote("minutes", "gateway:notitia-smart")[0])
        self.assertTrue(board.promote("minutes", "run:same", force=True)[0])

    def test_the_latest_marks_of_a_model_are_found(self):
        board.save(record("run:a", [0.2] * 5))
        board.save(dict(record("run:a", [0.4] * 6), fingerprint="def"))
        self.assertEqual(board.find("minutes", "run:a")["count"], 6)
        self.assertEqual(board.find("minutes", "run:a", fingerprint="abc")["count"], 5)
        self.assertIsNone(board.find("minutes", "run:a", fingerprint="xyz"))
        self.assertIsNone(board.find("answer", "run:a"))
        low, high = board.interval(record("run:a", [0.0, 1.0] * 10))
        self.assertTrue(0 <= low < 0.5 < high <= 1)


def reference_writer(task, found):
    """A stand-in model that writes the expected reply, a little slowly so its speed can be measured."""
    replies = {task.user_prompt(e["input"]): task.target_text(e["target"]) for e in found}

    def complete(system, user, limit):
        time.sleep(0.005)
        return replies[user]
    return complete


class EvaluateTest(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        patch = mock.patch.object(board, "EVALS", Path(self.folder.name) / "evals")
        patch.start()
        self.addCleanup(patch.stop)
        self.addCleanup(self.folder.cleanup)
        self.found = store.examples("minutes", sample=True)

    def test_a_record_carries_checks_categories_cases_and_speed(self):
        model = {"spec": "base:x", "label": "x", "kind": "base"}
        with redirect_stdout(io.StringIO()):
            record = evaluate.mark(model, minutes, self.found[:2], reference_writer(minutes, self.found), 0, 3,
                                   cases=self.found[2:])
        self.assertEqual((record["count"], len(record["cases"])), (2, 1))
        self.assertEqual(record["examples"][0]["categories"], {})
        self.assertEqual(record["examples"][0]["checks"]["no_invented_action"], [[True, ""]])
        self.assertIn("checks", record["cases"][0])
        self.assertGreater(record["examples"][0]["words"], 0)
        self.assertGreater(record["words_per_second"], 0)
        self.assertEqual(record["fingerprint"], store.fingerprint(self.found))
        self.assertEqual(record["metrics"]["score"], 1.0)
        self.assertTrue(board.has_checks(record))
        self.assertFalse(board.has_checks({"model": "x", "examples": []}))

    def test_the_references_default_when_the_recipe_has_none(self):
        references = ["gateway:notitia-smart", "gateway:notitia-fast"]
        self.assertEqual(evaluate.evaluation_settings({})["references"], references)
        self.assertTrue(evaluate.evaluation_settings({})["after_training"])
        self.assertEqual(evaluate.evaluation_settings(CONFIG)["references"], references)

    def test_only_missing_references_are_marked_again(self):
        board.save(dict(record("gateway:notitia-smart", [1.0], kind="gateway"), checks_version=checks.CHECKS_VERSION))
        board.save(record("gateway:notitia-fast", [1.0], kind="gateway"))
        self.assertEqual(evaluate.missing_references(CONFIG, "minutes", "abc"), ["gateway:notitia-fast"])
        self.assertEqual(evaluate.missing_references(CONFIG, "minutes", "other"),
                         ["gateway:notitia-smart", "gateway:notitia-fast"])

    def test_a_failing_reference_does_not_stop_the_others(self):
        writer = reference_writer(minutes, self.found)

        def out_of_credit(system, user, limit):
            raise GatewayError("crédits épuisés")

        def fake_completers(group):
            for model in group:
                yield model, out_of_credit if model["spec"] == "gateway:notitia-smart" else writer
        wanted = [{"spec": "gateway:notitia-smart", "label": "smart", "kind": "gateway"},
                  {"spec": "base:x", "label": "x", "kind": "base"},
                  {"spec": "gateway:notitia-fast", "label": "fast", "kind": "gateway"}]
        with redirect_stdout(io.StringIO()) as printed:
            saved = evaluate.mark_all(wanted, [minutes], {"minutes": self.found[:1]}, {"minutes": []}, fake_completers,
                                      save=False)
        # The models of the device come first: a reference that fails cannot cost their marks.
        self.assertEqual([r["model"] for r in saved], ["base:x", "gateway:notitia-fast"])
        self.assertIn("Référence impossible : smart (crédits épuisés)", printed.getvalue())

    def test_no_key_for_the_big_models_keeps_the_marks_of_the_device(self):
        writer = reference_writer(minutes, self.found)

        def without_key(group):
            for model in group:
                if model["kind"] == "gateway":
                    raise GatewayError("Aucune clé")
                yield model, writer
        wanted = [{"spec": "base:x", "label": "x", "kind": "base"},
                  {"spec": "gateway:notitia-smart", "label": "smart", "kind": "gateway"}]
        with redirect_stdout(io.StringIO()) as printed:
            saved = evaluate.mark_all(wanted, [minutes], {"minutes": self.found[:1]}, {"minutes": []}, without_key, save=False)
        self.assertEqual([r["model"] for r in saved], ["base:x"])
        self.assertIn("Aucune clé", printed.getvalue())

    def test_a_real_meeting_is_never_sent_to_a_big_model(self):
        real = dict(self.found[0], id="minutes-real-1", origin="consented", consent="accord-1")
        heard = {"base:x": [], "gateway:notitia-smart": []}
        writer = reference_writer(minutes, self.found)

        def listening(group):
            for model in group:
                def complete(system, user, limit, spec=model["spec"]):
                    heard[spec].append(user)
                    return writer(system, user, limit)
                yield model, complete
        wanted = [{"spec": "base:x", "label": "x", "kind": "base"},
                  {"spec": "gateway:notitia-smart", "label": "smart", "kind": "gateway"}]
        with redirect_stdout(io.StringIO()):
            saved = evaluate.mark_all(wanted, [minutes], {"minutes": [real] + self.found[1:2]}, {"minutes": []}, listening,
                                      save=False)
        # The device marks it; the gateway never hears its words, and its marks name the set it really saw.
        self.assertEqual((len(heard["base:x"]), len(heard["gateway:notitia-smart"])), (2, 1))
        self.assertEqual([r["count"] for r in saved], [2, 1])
        self.assertEqual(saved[1]["fingerprint"], store.fingerprint(store.shareable([real] + self.found[1:2])))
        self.assertEqual(store.shareable([real, self.found[1]]), [self.found[1]])

    def test_marks_already_taken_are_skipped(self):
        answers = store.examples("answer", sample=True)
        writers = {"minutes": reference_writer(minutes, self.found), "answer": reference_writer(answer, answers)}

        def complete(system, user, limit):
            return (writers["minutes"] if system == minutes.SYSTEM else writers["answer"])(system, user, limit)
        model = {"spec": "gateway:notitia-fast", "label": "fast", "kind": "gateway"}
        with redirect_stdout(io.StringIO()):
            saved = evaluate.mark_all([model], [minutes, answer], {"minutes": self.found[:1], "answer": answers[:1]},
                                      {"minutes": [], "answer": []}, lambda group: ((m, complete) for m in group),
                                      save=True, skip={("gateway:notitia-fast", "minutes")})
        self.assertEqual([r["task"] for r in saved], ["answer"])
        self.assertEqual(board.find("answer", "gateway:notitia-fast")["count"], 1)


class ModelsTest(unittest.TestCase):
    def test_a_model_is_named_the_same_way_everywhere(self):
        base = models.resolve("base", CONFIG)
        self.assertEqual((base["spec"], base["kind"], base["adapter"]), ("base:Qwen/Qwen3-1.7B", "base", None))
        self.assertEqual(models.resolve("base", CONFIG, smoke=True)["base"], "Qwen/Qwen3-0.6B")
        gateway = models.resolve("gateway:notitia-smart", CONFIG)
        self.assertEqual((gateway["kind"], gateway["alias"]), ("gateway", "notitia-smart"))
        for unknown in ("gateway", "adapter:", "champion"):
            with self.assertRaises(SystemExit):
                models.resolve(unknown, CONFIG)
        self.assertEqual(models.slug("run:notitia proto/1"), "run-notitia-proto-1")

    def test_a_module_remembers_its_base(self):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "adapter_config.json").write_text('{"base_model_name_or_path": "Qwen/Qwen3-0.6B"}', encoding="utf-8")
            found = models.resolve(f"adapter:{tmp}", CONFIG)
            self.assertEqual((found["kind"], found["base"]), ("adapter", "Qwen/Qwen3-0.6B"))
            self.assertIsNone(models.adapter_base(Path(tmp, "missing")))

    def test_size_reads_the_weights_index_without_loading(self):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "model.safetensors.index.json").write_text('{"metadata": {"total_size": 4000000000}}', encoding="utf-8")
            Path(tmp, "adapter").mkdir()
            Path(tmp, "adapter", "adapter_model.safetensors").write_bytes(b"0" * 1234)
            found = models.size({"kind": "adapter", "base": tmp, "adapter": str(Path(tmp, "adapter"))}, CONFIG)
            self.assertEqual(found, {"parameters": 2_000_000_000, "module_bytes": 1234, "quantized_bytes": 1_100_000_000})

    def test_size_reads_a_single_weights_file_header(self):
        header = json.dumps({"__metadata__": {}, "a": {"dtype": "BF16", "shape": [2, 3], "data_offsets": [0, 12]},
                             "b": {"dtype": "BF16", "shape": [4], "data_offsets": [12, 20]}}).encode("utf-8")
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "model.safetensors").write_bytes(len(header).to_bytes(8, "little") + header + b"\0" * 20)
            found = models.size({"kind": "base", "base": tmp}, CONFIG)
            self.assertEqual((found["parameters"], found["module_bytes"]), (10, None))

    def test_size_of_a_gateway_model_comes_from_the_recipe(self):
        self.assertEqual(models.size({"kind": "gateway", "spec": "gateway:notitia-fast"}, CONFIG)["parameters"],
                         24_000_000_000)
        unknown = models.size({"kind": "gateway", "spec": "gateway:notitia-smart"}, CONFIG)
        self.assertEqual(unknown, {"parameters": None, "module_bytes": None, "quantized_bytes": None})
        self.assertIsNone(models.size({"kind": "base", "base": "nobody/not-downloaded"}, CONFIG)["parameters"])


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


class TryTest(unittest.TestCase):
    # « try » is a keyword: the module can only be imported by name, as __main__ does.
    read_text = staticmethod(importlib.import_module("notitia_train.try").read_text)

    def test_reads_utf8_with_bom(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, "reunion.txt")
            path.write_bytes("﻿Moi : déjà fini.\n".encode("utf-8"))
            self.assertEqual(self.read_text(path), "Moi : déjà fini.")

    def test_clear_message_on_bad_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            empty = Path(tmp, "vide.txt")
            empty.write_text("  \n", encoding="utf-8")
            ansi = Path(tmp, "ansi.txt")
            ansi.write_bytes("Moi : déjà fini.".encode("cp1252"))
            for path in (Path(tmp, "absent.txt"), empty, ansi):
                with self.assertRaises(SystemExit):
                    self.read_text(path)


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
