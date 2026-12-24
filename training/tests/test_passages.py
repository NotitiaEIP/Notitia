"""The questions of the workshop are asked as the core asks them: its passages, its count, the same silence."""

import json
import random
import tempfile
import unittest
from pathlib import Path

from notitia_train import generate, hub, store
from notitia_train.tasks import answer
from notitia_train.tasks.appsource import APP_ROOT, rust_constants
from notitia_train.tasks.passages import MOST_SOURCES, WORDS, Shelf, cut
from notitia_train.tasks.text import plain

FILLER = "on regarde ce sujet ensemble pendant la prochaine réunion du groupe"


def meeting(name, *lines, day="2026-11-06"):
    """`lines`: (speaker, text), one every ten seconds."""
    return {"id": name, "origin": "synthetic", "status": "ok", "target": {"summary": "x", "decisions": [], "actions": []},
            "input": {"day": day, "lines": [{"at": n * 10, "speaker": who, "text": text} for n, (who, text) in enumerate(lines)]}}


def long(who, start):
    """A line that fills a passage by itself."""
    return who, f"{start} " + " ".join([FILLER] * 7)


class PassagesTest(unittest.TestCase):
    def test_the_numbers_are_the_ones_of_the_core(self):
        folder = APP_ROOT / "core" / "src" / "search"
        if not folder.is_dir():
            self.skipTest("workshop copied out of the app's repo")
        self.assertEqual(rust_constants(folder / "passages.rs")["WORDS"], str(WORDS))
        self.assertEqual(rust_constants(folder / "answer.rs")["MOST_SOURCES"], str(MOST_SOURCES))

    def test_passages_are_cut_as_the_core_cuts_them(self):
        def words(count):
            return " ".join(["mot"] * count)
        self.assertEqual([p["ats"] for p in cut(meeting("m", ("A", words(50)), ("A", words(30)), ("A", words(1))))], [[0, 10], [20]])
        self.assertEqual([p["ats"] for p in cut(meeting("m", ("A", words(3)), ("A", words(200)), ("A", words(3))))], [[0], [10], [20]])
        two = meeting("m", ("A", "On garde le 15."), ("B", " "), ("B", "Très bien."))
        self.assertEqual([(p["name"], p["text"]) for p in cut(two)], [(None, "On garde le 15. Très bien.")])
        self.assertEqual([(p["name"], p["text"]) for p in cut(two, named=True)], [("A", "On garde le 15."), ("B", "Très bien.")])


class OnPhoneTest(unittest.TestCase):
    said = meeting("m-1", long("Nora", "Bonjour."), long("Nora", "Avant."), long("Lucas", "La démo est fixée au quinze novembre."),
                   long("Nora", "Après."), long("Paul", "Le budget des affiches monte à trois cents euros."))
    other = meeting("m-2", *[long("Inès", f"Point {n} sur la cantine.") for n in range(6)], day="2026-11-13")
    shelf = Shelf([said, other])
    question = "Quand est fixée la démo ?"

    def ask(self, target, hidden=None, question=None, at=20):
        return answer.on_phone(question or self.question, target, {3: {"meeting": "m-1", "at": at}},
                               [{"meeting": "m-1", "at": 40}], self.shelf, random.Random(2), hidden=hidden)

    def test_an_answer_keeps_its_source_under_its_new_number(self):
        passages, supporting, target = self.ask({"answer": "La démo est fixée au quinze novembre [3].", "follow_ups": [
            "Quel budget pour les affiches ?", "Qui répare le toit du gymnase ?"]})
        self.assertEqual((len(passages), len(supporting)), (MOST_SOURCES, 1))
        self.assertIn("quinze novembre", passages[supporting[0] - 1]["text"])
        self.assertEqual(target["answer"], f"La démo est fixée au quinze novembre [{supporting[0]}].")
        # Only the follow-up a passage still answers stays.
        self.assertEqual(target["follow_ups"], ["Quel budget pour les affiches ?"])
        self.assertEqual({p["name"] for p in passages}, {None})

    def test_silence_leaves_out_the_answer_and_what_surrounds_it(self):
        passages, supporting, target = self.ask({"answer": None}, hidden="La démo est fixée au quinze novembre [3].")
        self.assertEqual((supporting, target), ([], {"answer": None, "follow_ups": []}))
        said = " ".join(p["text"] for p in passages)
        self.assertFalse(any(words in said for words in ("quinze", "Avant.", "Après.")))

    def test_names_come_back_for_a_speaker_nobody_says_aloud(self):
        told = "Lucas dit que la démo est fixée au quinze novembre [3]."
        for target, hidden in (({"answer": told}, None), ({"answer": None}, told)):
            passages, _, _ = self.ask(target, hidden)
            self.assertNotIn(None, {p["name"] for p in passages})

    def test_a_source_that_is_gone_loses_its_citation(self):
        self.assertEqual(answer.renumbered("Oui [1, 3], et non [2].", {1: 4, 3: 4}), "Oui [4], et non.")


class MadeUpTest(unittest.TestCase):
    """The data as committed: what the training reads."""
    meetings = {m["id"]: m for m in store.examples("minutes", statuses=None)}
    questions = [e for e in store.examples("answer")]

    def test_a_question_never_shows_a_meeting_of_the_other_side(self):
        texts = {side: " ".join(plain(line["text"]) for m in self.meetings.values() if store.side(m, 0.1) == side
                                for line in m["input"]["lines"]) for side in ("train", "test")}
        for e in self.questions:
            side = store.side(e, 0.1)
            self.assertEqual(side, store.side(self.meetings[e["meta"]["meeting"]], 0.1), e["id"])
            for passage in e["input"]["passages"]:
                self.assertIn(plain(passage["text"]), texts[side], e["id"])

    def test_nothing_but_the_words_tells_whether_to_answer(self):
        def share(found):
            return sum(not e["target"]["answer"] for e in found) / len(found)
        train = store.split(self.questions, 0.1)[0]
        named = [e for e in train if any(p["name"] for p in e["input"]["passages"])]
        self.assertTrue(0.35 < share(train) < 0.5, share(train))
        self.assertTrue(0.3 < share(named) < 0.5, share(named))
        # Shuffled: one time in four at each place, give or take chance on some 140 questions.
        places = [e["truth"]["supporting"][0] for e in train if len(e["truth"]["supporting"]) == 1 and len(e["input"]["passages"]) == 4]
        self.assertTrue(all(0.13 < places.count(n) / len(places) < 0.37 for n in range(1, 5)))


class Teacher:
    """Writes the question asked of it, then answers as told."""
    def __init__(self, reply):
        self.reply, self.asked = reply, []

    def chat(self, model, messages, temperature=0.7):
        self.asked.append(messages)
        if len(self.asked) > 1:
            return self.reply(messages[1]["content"])
        cited = messages[1]["content"].split("par exemple [")[1][0]
        return f"QUESTION: Où en est ce point ?\nREPONSE: Il avance bien [{cited}]."


class GenerationTest(unittest.TestCase):
    def test_a_new_question_is_checked_on_what_the_phone_would_show(self):
        meetings = [m for m in store.examples("minutes") if store.side(m, 0.1) == "train"][:12]
        corpus = {"minutes": meetings, "shelves": dict.fromkeys([m["id"] for m in meetings], Shelf(meetings))}
        teacher = Teacher(lambda prompt: "NOTHING")
        example = answer.make_example(teacher, {"model": "a", "verifier": "b"}, 1, 0, corpus, focus="muettes")
        self.assertEqual((example["status"], example["target"]["answer"]), ("ok", None))
        self.assertEqual(teacher.asked[1][1]["content"], answer.user_prompt(example["input"]))
        self.assertGreater(max(len(p["text"].split()) for p in example["input"]["passages"]), 40)

    def test_each_meeting_finds_the_passages_of_its_side(self):
        shelves = generate.corpus(0.1)["shelves"]
        for name in list(shelves)[::40]:
            sides = {store.side(m, 0.1) for m in shelves[name].meetings.values()}
            self.assertEqual(len(sides), 1)
            self.assertIn(name, shelves[name].meetings)


class FreshTrainingTest(unittest.TestCase):
    def test_a_new_training_never_resumes_from_the_one_before(self):
        with tempfile.TemporaryDirectory() as tmp:
            checkpoints, copy = Path(tmp, "checkpoints"), Path(tmp, "hub")

            def saved(path, step):
                path.mkdir(parents=True)
                (path / "trainer_state.json").write_text(json.dumps({"global_step": step}), encoding="utf-8")
            saved(checkpoints / "checkpoint-132", 132)
            saved(copy / "last-checkpoint", 132)
            hub.set_aside(checkpoints, copy)
            self.assertIsNone(hub.resume_point(checkpoints, copy, None, None))
            # Stopped early and started again: the module of the first training is still there.
            saved(checkpoints / "checkpoint-25", 25)
            hub.set_aside(checkpoints, copy)
            hub.set_aside(checkpoints, copy)
            kept = sorted(path.name for path in Path(tmp).glob("checkpoints-avant-*/checkpoint-*"))
            self.assertEqual(kept, ["checkpoint-132", "checkpoint-25"])


if __name__ == "__main__":
    unittest.main()
