import random
import unittest
from datetime import date

from notitia_train import store
from notitia_train.tasks import TASKS, answer, minutes
from notitia_train.tasks.appsource import contract_state, rust_constant, rust_template
from notitia_train.tasks.text import align, similarity, stems, unsourced_names

SAMPLES = {name: store.examples(name, sample=True) for name in TASKS}


class ContractTest(unittest.TestCase):
    def test_prompts_are_the_ones_of_the_app(self):
        # 'unknown' when the app is not cloned next to this repo: nothing to compare with.
        for task in TASKS.values():
            self.assertIn(contract_state(task), ("same", "unknown"), f"{task.NAME}: the app changed its prompt")

    def test_samples_are_written_in_the_asked_format(self):
        for name, task in TASKS.items():
            self.assertGreaterEqual(len(SAMPLES[name]), 3)
            for example in SAMPLES[name]:
                self.assertEqual(store.check(example), [])
                result = task.score(example, task.target_text(example["target"]))
                self.assertEqual(result["problems"], [], example["id"])
                self.assertEqual(result["score"], 1.0, example["id"])


class TextTest(unittest.TestCase):
    def test_stems_meet_across_endings_and_accents(self):
        self.assertEqual(stems("Envoyer les devis"), stems("il envoie le devis"))
        self.assertGreater(similarity("Report de l'audit interne en janvier", "L'audit est décalé à janvier"), 0.3)
        self.assertEqual(similarity("Réserver la salle", "Payer la facture"), 0)

    def test_align_gives_each_item_one_partner(self):
        pairs = align(["b", "a", "z"], ["a", "b"], lambda x, y: float(x == y), 0.5)
        self.assertEqual(pairs, [(0, 1), (1, 0)])

    def test_unsourced_names(self):
        source = "[00:03] Karim prépare le devis pour jeudi."
        self.assertEqual(unsourced_names("Le devis est préparé par Karim. Sophie le relit.", source), [])
        self.assertEqual(unsourced_names("Le devis est relu par Sophie et Karim.", source), ["Sophie"])


def said(*lines):
    return [{"at": at, "text": text} for at, text in lines]


class MinutesContractTest(unittest.TestCase):
    """The same cases as the core's tests (core/src/minutes): both sides must read a reply the same way."""

    def test_prompt_gives_the_day_and_the_timed_lines_but_not_the_failed_ones(self):
        prompt = minutes.user_prompt({"day": "2026-11-06", "lines": said(
            (5, "Bonjour à tous."), (30, None), (123, "Lucas prépare la démo."), (124, " "))})
        self.assertEqual(prompt, "Meeting of 2026-11-06 (friday).\n\n[00:05] Bonjour à tous.\n[02:03] Lucas prépare la démo.\n")
        self.assertEqual(minutes.timer(3725), "1:02:05")

    def test_every_kind_of_line_is_read(self):
        lines = said((5, "On fixe la démo au 15 novembre."), (9, "Et on garde le violet."))
        parsed = minutes.parse("SUMMARY: L’équipe a préparé la démo.\nDECISION: La démo a lieu le 15 novembre. | 00:05\n"
                               "DECISION: On garde le violet. | 00:09\nACTION: Préparer la démo | Lucas | 2026-11-13\n"
                               "ACTION: Réserver la salle | - | -", lines)
        self.assertEqual(parsed["summary"], "L’équipe a préparé la démo.")
        self.assertEqual(parsed["decisions"], [{"text": "La démo a lieu le 15 novembre.", "at": 5},
                                               {"text": "On garde le violet.", "at": 9}])
        self.assertEqual(parsed["actions"], [
            {"text": "Préparer la démo", "owner": "Lucas", "due": "2026-11-13", "at": None},
            {"text": "Réserver la salle", "owner": None, "due": None, "at": None}])

    def test_an_action_points_to_its_line_by_its_time(self):
        lines = said((5, "Bonjour à tous."), (123, "Lucas, tu prépares la démo pour vendredi ?"))
        self.assertEqual(minutes.parse("ACTION: Préparer la démo | Lucas | 2026-11-13 | [02:03]", lines)["actions"][0]["at"], 123)
        self.assertEqual(minutes.parse("ACTION: Préparer la démo | Lucas | - | 2:03", lines)["actions"][0]["at"], 123)

    def test_a_time_that_points_to_no_line_gives_no_source(self):
        parsed = minutes.parse("ACTION: Réserver la salle | - | - | 04:00\nACTION: Relire la PR | Adam | - | 00:30\n"
                               "ACTION: Envoyer le devis | Adam | - | -\nACTION: Choisir la police | Clément | -",
                               said((5, "Bonjour à tous."), (30, None)))
        self.assertEqual([a["at"] for a in parsed["actions"]], [None] * 4)
        self.assertEqual(parsed["actions"][3]["text"], "Choisir la police")

    def test_a_bar_in_the_task_keeps_the_fields_in_place(self):
        action = minutes.parse("ACTION: Choisir A | B | Paul | 2026-11-20 | 00:12",
                               said((12, "On choisit entre A et B, Paul tranche.")))["actions"][0]
        self.assertEqual(action, {"text": "Choisir A | B", "owner": "Paul", "due": "2026-11-20", "at": 12})

    def test_a_date_in_another_format_is_dropped_but_not_its_action(self):
        action = minutes.parse("ACTION: Envoyer le devis | Adam | vendredi prochain", [])["actions"][0]
        self.assertEqual((action["owner"], action["due"]), ("Adam", None))

    def test_reasoning_bullets_and_other_lines_are_ignored(self):
        lines = said((0, "On garde le violet."))
        parsed = minutes.parse("<think>DECISION: pas une vraie décision | 00:00</think>\nVoici le compte rendu :\n"
                               "- DECISION: On garde le violet. | 00:00\n* action: Choisir la police\nACTION:  | Lucas | -",
                               lines)
        self.assertEqual([d["text"] for d in parsed["decisions"]], ["On garde le violet."])
        self.assertEqual([a["text"] for a in parsed["actions"]], ["Choisir la police"])
        self.assertEqual(parsed["summary"], "")
        # A reasoning cut before its end hides all that follows.
        self.assertEqual(minutes.parse("<THINK>SUMMARY: peut-être…", lines)["summary"], "")
        self.assertEqual(minutes.parse("<think>a</think>SUMMARY: Un.\n<Think>b</think>\nSUMMARY: Deux.", lines)["summary"],
                         "Un. Deux.")

    def test_what_a_model_writes_for_an_empty_list_is_not_an_item(self):
        parsed = minutes.parse("SUMMARY: -\nDECISION: -\nDECISION: Aucune décision n’a été prise lors de cette réunion. | 00:00\n"
                               "DECISION: Aucune décision formelle n'a été prise. | 00:00\nDECISION: Pas de décision. | 00:00\n"
                               "DECISION: Néant | 00:00\nACTION: -\nACTION: Aucune action. | - | -\n"
                               "ACTION: Aucune tâche attribuée.\nACTION: Pas d’action à signaler. | - | - | 00:00\nACTION: N/A",
                               said((0, "Rien de neuf cette semaine.")))
        self.assertEqual(parsed, {"summary": "", "decisions": [], "actions": []})

    def test_a_real_item_that_starts_with_aucune_is_kept(self):
        parsed = minutes.parse("DECISION: Aucune action marketing avant janvier. | 00:00\n"
                               "DECISION: Aucun budget supplémentaire n’est accordé. | 00:01\n"
                               "ACTION: Rien changer au logo avant la démo | Adam | -",
                               said((0, "Pas de marketing."), (1, "Pas un euro de plus.")))
        self.assertEqual(len(parsed["decisions"]), 2)
        self.assertEqual([a["text"] for a in parsed["actions"]], ["Rien changer au logo avant la démo"])

    def test_a_decision_that_points_to_no_line_was_made_up_and_is_left_out(self):
        parsed = minutes.parse("DECISION: Le budget passe à 50 000 €.\nDECISION: Le budget passe à 50 000 €. | -\n"
                               "DECISION: Le budget passe à 50 000 €. | 12:00\nDECISION: Le budget passe à 50 000 €. | 00:30\n"
                               "DECISION: On garde le violet | 00:05", said((5, "On garde le violet."), (30, None)))
        self.assertEqual(parsed["decisions"], [{"text": "On garde le violet", "at": 5}])

    def test_a_time_is_read_as_the_core_reads_it(self):
        for text, second in [("00:05", 5), ("0:05", 5), (" [00:05] ", 5), ("75:00", 4500), ("[1:02:03]", 3723)]:
            self.assertEqual(minutes._second(text), second, text)
        for text in ["", "-", "5", "00:60", "1:60:00", "a:05", "-1:05", "1:2:3:4", "123:00", "00:05 environ", "１:05"]:
            self.assertIsNone(minutes._second(text), text)

    def test_format_problems(self):
        self.assertEqual(minutes.format_problems("SUMMARY: Point.\nDECISION: -\nACTION: -"), [])
        problems = minutes.format_problems("Voici :\nSUMMARY: Point.\nACTION: Relire | Adam | - \n"
                                           "ACTION: Tester | - | jeudi | 00:05")
        self.assertEqual(problems, ["action sans ses quatre champs", "aucune ligne DECISION:",
                                    "date qui n'est pas AAAA-MM-JJ", "ligne hors format"])
        self.assertEqual(minutes.format_problems("SUMMARY: The meeting discussed the budget.\nDECISION: -\nACTION: -"),
                         ["résumé en anglais"])

    def test_format_problems_with_the_times(self):
        lines = said((5, "On garde le violet."))
        reply = "SUMMARY: Point.\nDECISION: On garde le violet.\nDECISION: On garde le vert. | vers 5 s\nACTION: Tester | - | - | 00:09"
        self.assertEqual(minutes.format_problems(reply, lines),
                         ["décision sans son heure", "heure illisible", "heure qui ne renvoie à aucune ligne"])
        self.assertEqual(minutes.format_problems("SUMMARY: Point.\nDECISION: On garde le violet. | 00:05\n"
                                                 "ACTION: Tester | - | - | -", lines), [])

    def test_prompt_is_read_from_the_rust_source(self):
        source = ('fn instructions(part: bool) -> String {\n    format!(\n        "Write {scope}the {SUMMARY} \\\n'
                  '         line, {{braces}} kept.\\n{NONE}"\n    )\n}\n')
        self.assertEqual(rust_template(source, {"SUMMARY": "SUMMARY:", "NONE": "-"}, "instructions", {"scope": ""}),
                         "Write the SUMMARY: line, {braces} kept.\n-")
        self.assertIsNone(rust_template(source, {}, "merging", {}))


class MinutesMarksTest(unittest.TestCase):
    example = SAMPLES["minutes"][0]

    def test_an_invented_action_and_a_guessed_owner_cost_points(self):
        reply = ("SUMMARY: Point sur la démo.\nDECISION: La démo aura lieu le 15 novembre. | 00:20\n"
                 "ACTION: Préparer la répétition | Lucas | 2026-11-12 | 00:34\n"
                 "ACTION: Rédiger le registre RGPD | Nathan | 2026-11-30 | 00:49\n"
                 "ACTION: Refaire le logo | Nathan | - | 01:06")
        result = minutes.score(self.example, reply)
        self.assertTrue(result["format"])
        self.assertEqual(result["actions"], {"found": 3, "expected": 2, "matched": 2})
        self.assertEqual(result["owners"], {"right": 1, "of": 2, "wrong": [1]})
        self.assertEqual(result["dues"], {"right": 2, "of": 2, "wrong": [], "invented": []})
        self.assertEqual(result["invented"], ["Refaire le logo"])
        self.assertEqual(result["trapped"], ["souhait_sans_volontaire"])
        self.assertLess(result["score"], 1)

    def test_nothing_expected_and_nothing_found_is_a_full_mark(self):
        quiet = SAMPLES["minutes"][1]
        self.assertEqual(minutes.score(quiet, "SUMMARY: Point planning.\nDECISION: -\nACTION: -")["score"], 1.0)
        self.assertLess(minutes.score(quiet, "SUMMARY: Point.\nDECISION: On demande des renforts au pool. | 00:18\nACTION: -")["score"], 1)

    def test_summary_of_several_meetings(self):
        scores = [minutes.score(e, minutes.target_text(e["target"])) for e in SAMPLES["minutes"]]
        summary = minutes.summarize(scores)
        self.assertEqual((summary["score"], summary["actions"], summary["invented"]), (1.0, 1.0, 0.0))


class CategoriesTest(unittest.TestCase):
    def test_a_date_for_a_vague_deadline_is_invented_not_wrong(self):
        vague = SAMPLES["minutes"][2]
        result = minutes.score(vague, minutes.target_text(vague["target"]).replace("| - | -", "| - | 2026-06-18"))
        self.assertEqual((result["dues"]["wrong"], result["dues"]["invented"]), ([], [0]))
        self.assertEqual(minutes.categories(vague, result), {"dates_inventees": 1})

    def test_a_trap_taken_for_an_action_is_counted_as_its_trap(self):
        example = SAMPLES["minutes"][0]
        reply = minutes.target_text(example["target"]) + "\nACTION: Refaire le logo | Nathan | - | 01:06"
        self.assertEqual(minutes.categories(example, minutes.score(example, reply)), {"piege_souhait_sans_volontaire": 1})

    def test_a_wrong_date_and_a_missed_decision(self):
        example = SAMPLES["minutes"][0]
        reply = "SUMMARY: Point démo.\nDECISION: -\nACTION: Préparer la répétition de la démo | Lucas | 2026-11-13 | 00:34\n" \
                "ACTION: Rédiger le registre RGPD | - | 2026-11-30 | 00:49"
        self.assertEqual(minutes.categories(example, minutes.score(example, reply)),
                         {"dates_fausses": 1, "decisions_oubliees": 1})

    def test_answer_categories(self):
        cited, silent, both = SAMPLES["answer"]
        self.assertEqual(answer.categories(silent, answer.score(silent, "Paul s'en occupe [1].")),
                         {"repond_au_lieu_de_se_taire": 1})
        self.assertEqual(answer.categories(both, answer.score(both, "Trois infirmières sont en congé [1].")),
                         {"source_oubliee": 1})
        self.assertEqual(answer.categories(cited, answer.score(cited, "NOTHING")), {"se_tait_au_lieu_de_repondre": 1})
        self.assertEqual(answer.categories(cited, answer.score(cited, answer.target_text(cited["target"]))), {})

    def test_every_category_has_a_label(self):
        for task in TASKS.values():
            for example in SAMPLES[task.NAME]:
                for name in task.categories(example, task.score(example, "")):
                    self.assertIn(name, task.CATEGORIES)


class FocusTest(unittest.TestCase):
    def test_no_focus_keeps_todays_plans_and_a_focus_shapes_them(self):
        self.assertEqual(minutes.skeleton(1, 7), minutes.skeleton(1, 7, focus=None))
        dated = [minutes.skeleton(1, i, focus="dates") for i in range(20)]
        self.assertTrue(all(2 <= len(p["actions"]) <= 4 and all(a["due"] for a in p["actions"]) for p in dated))
        vague = [minutes.skeleton(1, i, focus="floues") for i in range(20)]
        self.assertTrue(all(p["actions"] and not any(a["due"] for a in p["actions"]) for p in vague))
        self.assertTrue(any(a["due_said"] for p in vague for a in p["actions"]))
        anonymous = [minutes.skeleton(1, i, focus="anonymes") for i in range(20)]
        self.assertTrue(all(p["actions"] and not any(a["owner"] for a in p["actions"]) for p in anonymous))
        self.assertTrue(all(len(minutes.skeleton(1, i, focus="decisions")["decisions"]) >= 2 for i in range(20)))
        empty = [minutes.skeleton(1, i, focus="vide") for i in range(20)]
        self.assertTrue(all(not p["actions"] and not p["decisions"] and 1 <= len(p["traps"]) <= 2 for p in empty))
        trapped = [minutes.skeleton(1, i, focus="pieges:deja_fait") for i in range(20)]
        self.assertTrue(all([t["kind"] for t in p["traps"]].count("deja_fait") == 1 and len(p["traps"]) == 2
                            for p in trapped))
        self.assertEqual(minutes.skeleton(1, 3, focus="dates"), minutes.skeleton(1, 3, focus="dates"))
        self.assertNotEqual(minutes.skeleton(1, 3, focus="dates"), minutes.skeleton(1, 3))
        with self.assertRaises(ValueError):
            minutes.skeleton(1, 3, focus="inconnu")

    def test_every_focus_has_a_label_and_every_category_points_to_a_known_focus(self):
        self.assertEqual(set(minutes.FOCUS), {"dates", "floues", "anonymes", "decisions", "vide"}
                         | {f"pieges:{kind}" for kind in minutes.TRAPS})
        self.assertEqual(set(answer.FOCUS), {"muettes", "deux_sources"})
        for task in TASKS.values():
            self.assertTrue(set(task.CATEGORY_FOCUS.values()) <= set(task.FOCUS))
            self.assertTrue(set(task.CATEGORY_FOCUS) <= set(task.CATEGORIES))
            self.assertGreater(task.COST_PER_EXAMPLE, 0)
        self.assertEqual(minutes.CATEGORY_FOCUS["piege_date_passee"], "pieges:date_passee")
        self.assertEqual(answer.CATEGORY_FOCUS, {"repond_au_lieu_de_se_taire": "muettes", "source_oubliee": "deux_sources"})

    def test_answer_focus(self):
        meetings = store.examples("minutes")

        def plans(focus):
            found = []
            for index in range(30):
                try:
                    found.append(answer.plan(1, index, meetings, focus=focus))
                except ValueError:
                    continue
            return found
        silent, double = plans("muettes"), plans("deux_sources")
        self.assertGreater(min(len(silent), len(double)), 10)
        self.assertTrue(all(not p["answerable"] and p["distractors"] for p in silent))
        self.assertTrue(all(p["answerable"] and len(p["supporting"]) == 2 for p in double))
        self.assertEqual(answer.plan(1, 4, meetings), answer.plan(1, 4, meetings, focus=None))


class MinutesDataTest(unittest.TestCase):
    def test_same_seed_same_plan(self):
        self.assertEqual(minutes.skeleton(1, 7), minutes.skeleton(1, 7))
        self.assertNotEqual([minutes.skeleton(1, i) for i in range(5)], [minutes.skeleton(2, i) for i in range(5)])

    def test_a_said_deadline_means_the_date_the_code_gives(self):
        friday = date(2026, 11, 6)
        rng = random.Random(3)
        for _ in range(300):
            said, iso = minutes.precise_due(friday, rng)
            due = date.fromisoformat(iso)
            self.assertGreater(due, friday, said)
            first = said.split()[0]
            if first in minutes.FRENCH_DAYS:
                self.assertEqual(minutes.FRENCH_DAYS[due.weekday()], first)
                # « jeudi » alone is this week's or next week's, never further.
                self.assertLessEqual((due - friday).days, 14 if "prochaine" in said else 6, said)

    def test_a_short_reply_runs_into_what_follows_as_in_the_app(self):
        turns = [("Karim", "Bon, on commence la réunion de ce matin avec le devis."), ("Sophie", "Oui."),
                 ("Karim", "Je propose qu'on valide le devis de mille euros aujourd'hui."), ("Sophie", "D'accord.")]
        lines, clock = minutes.timed_lines(turns, random.Random(1))
        text = " ".join(line["text"] for line in lines)
        self.assertEqual(text, " ".join(reply for _, reply in turns))
        self.assertTrue(all(len(line["text"].split()) >= minutes.MIN_LINE_WORDS for line in lines))
        self.assertEqual([line["at"] for line in lines], sorted({line["at"] for line in lines}))
        self.assertGreater(clock, lines[-1]["at"])

    spec = {"domain": "commerce", "meeting": "réunion client", "day": "2026-11-06", "absent": "Paul",
            "people": ["Karim", "Sophie", "Lucas"], "decisions": [{"by": "Karim"}], "topics": 1,
            "traps": [{"kind": "deja_fait", "who": "Lucas"}],
            "actions": [{"who": "Sophie", "asker": "Karim", "owner": "Sophie", "due_said": "jeudi", "due": "2026-11-12"},
                        {"who": "Lucas", "asker": None, "owner": None, "due_said": None, "due": None}]}
    reply = ("=== FICHE ===\nD1: La remise de dix pour cent est acceptée.\nA1: envoyer le contrat signé.\n"
             "A2: Relancer les impayés\nP1: Lucas a déjà appelé le comptable.\nT1: le client Durand\n"
             "=== D1 ===\nKarim : Bon, je propose qu'on accepte leur remise de dix pour cent sur ce contrat.\n"
             "Sophie : Oui, ça me paraît raisonnable vu les volumes.\nLucas : D'accord, on accepte la remise, c'est validé.\n"
             "=== A1 ===\nKarim : Sinon, il faut envoyer le contrat signé au client.\n"
             "Karim : Sophie, tu peux t'en charger pour jeudi ?\nSophie : Oui, pas de souci, je l'envoie.\n"
             "=== A2 ===\nSophie : Autre point, les impayés du trimestre ne sont toujours pas relancés.\n"
             "Karim : Oui, ça traîne depuis un moment cette histoire.\nLucas : Bon, je m'en occupe de la relance des impayés.\n"
             "=== P1 ===\nLucas : Au fait, j'ai déjà appelé le comptable hier pour les factures.\n"
             "Karim : Ah très bien, donc c'est réglé de ce côté.\nSophie : Parfait, une chose de moins à faire.\n"
             "=== T1 ===\nSophie : Sinon le client Durand, euh, ils sont contents du dernier lot.\n"
             "Karim : Oui, ils en ont commandé huit cents pièces le mois dernier.\nLucas : C'est notre plus gros client cette année.\n")

    def test_the_brief_of_each_block_is_checked_by_the_code(self):
        fiche, written = minutes.read_teacher(self.reply, self.spec)
        self.assertEqual(minutes.slots(self.spec), ["D1", "A1", "A2", "P1", "T1"])
        self.assertEqual([minutes.block_problems(self.spec, slot, written[slot]) for slot in written], [[]] * 5)
        named = [("Karim", "Lucas, tu t'en occupes ?"), ("Lucas", "Oui, je m'en occupe."), ("Sophie", "Merci.")]
        self.assertEqual(minutes.block_problems(self.spec, "A2", named),
                         ["le prénom de Lucas est prononcé, alors que personne ne doit le dire dans ce bloc"])
        self.assertEqual(minutes.block_problems(self.spec, "A1", written["A2"]), [
            "personne ne prononce le prénom de Sophie en lui confiant la tâche",
            "l'échéance « jeudi » n'est pas dite mot pour mot"])
        with self.assertRaises(ValueError):
            minutes.read_teacher(self.reply.split("=== T1 ===")[0], self.spec)

    def test_an_example_is_built_from_the_plan_not_from_the_teacher(self):
        fiche, written = minutes.read_teacher(self.reply, self.spec)
        example, spans = minutes.assemble(self.spec, fiche, written, ["T1", "A2", "D1", "P1", "A1"], seed=1, index=0)
        actions = example["target"]["actions"]
        # In the order of the meeting, not of the plan.
        self.assertEqual([a["slot"] for a in actions], ["A2", "A1"])
        self.assertEqual((actions[1]["text"], actions[1]["owner"], actions[1]["due"]), ("Envoyer le contrat signé", "Sophie", "2026-11-12"))
        self.assertIsNone(actions[0]["owner"])
        said = {line["at"]: line["text"] for line in example["input"]["lines"]}
        self.assertIn("remise", said[example["target"]["decisions"][0]["at"]])
        self.assertEqual(example["truth"]["traps"][0]["kind"], "deja_fait")
        self.assertEqual(minutes.score(example, minutes.target_text(example["target"]))["score"], 1.0)

        decided = minutes.timer(example["target"]["decisions"][0]["at"])
        agreeing = f"SUMMARY: Point client.\nDECISION: On accepte la remise de dix pour cent. | {decided}\n" \
                   "ACTION: Relancer les impayés | - | - | -\nACTION: Envoyer le contrat signé | Sophie | 2026-11-13 | -"
        self.assertEqual(minutes.disagreements(example, agreeing, spans), {})
        # A reader that falls into a planned trap is wrong, not the meeting; one that guesses a name blames its block.
        straying = agreeing.replace("impayés | -", "impayés | Lucas") + "\nACTION: Appeler le comptable | Lucas | - | -" \
                                                                         "\nACTION: Commander huit cents pièces | - | - | -"
        found = minutes.disagreements(example, straying, spans)
        self.assertEqual(sorted(found), ["A2", "T1"])
        self.assertIn("en trop", found["T1"])

    def test_a_pasted_transcript_becomes_timed_lines(self):
        timed = minutes.read_input("[00:05] Bonjour à tous.\n[1:02:03] On valide le budget.", day="2026-11-06")
        self.assertEqual([line["at"] for line in timed["lines"]], [5, 3723])
        spoken = minutes.read_input("Moi : Bonjour à tous, on commence par le budget.\nIntervenant A : Oui, il reste 2 000 euros.")
        self.assertEqual(spoken["lines"][0]["speaker"], "Moi")
        self.assertIn("2 000 euros", " ".join(line["text"] for line in spoken["lines"]))
        with self.assertRaises(ValueError):
            minutes.read_input("  \n")


class AnswerTest(unittest.TestCase):
    cited, silent, both = SAMPLES["answer"]

    def test_prompt_is_the_one_the_core_writes(self):
        # The same passages as the core's test the_model_reads_each_passage_after_the_day_of_its_meeting.
        prompt = answer.user_prompt({"question": "Qui prépare la démo ?", "passages": [
            {"day": "2026-12-15", "name": "1", "text": "On garde le 15 novembre."},
            {"day": "2026-12-15", "name": None, "text": "Le budget reste à zéro."}]})
        self.assertEqual(prompt, "[1] 2026-12-15 (tuesday), speaker 1: On garde le 15 novembre.\n"
                                 "[2] 2026-12-15 (tuesday): Le budget reste à zéro.\n\nQuestion : Qui prépare la démo ?")

    def test_instructions_are_read_from_a_rust_constant(self):
        source = 'const MOST: usize = 4;\nconst INSTRUCTIONS: &str = "Answer [1].\nSay \\"NOTHING\\" \\\n    else.";\n'
        self.assertEqual(rust_constant(source, "INSTRUCTIONS"), 'Answer [1].\nSay "NOTHING" else.')
        self.assertIsNone(rust_constant(source, "FOLLOW_UP"))

    def test_an_answer_that_cites_nothing_is_not_trusted(self):
        self.assertIsNone(answer.parse("NOTHING", 3))
        self.assertIsNone(answer.parse("La démo est le 15 novembre.", 3))
        self.assertIsNone(answer.parse("La démo est le 15 novembre [7].", 3))
        parsed = answer.parse("<think>[3]</think>La démo est le 15 novembre [2, 1].\nfollow-up: Qui répète ?\nFOLLOW-UP: Où ?\nFOLLOW-UP: Quand ?", 3)
        self.assertEqual(parsed, {"text": "La démo est le 15 novembre.", "cited": [2, 1], "follow_ups": ["Qui répète ?", "Où ?"]})

    def test_marks(self):
        self.assertEqual(answer.score(self.silent, "NOTHING")["score"], 1.0)
        self.assertEqual(answer.score(self.silent, "Paul s'en occupe [1].")["score"], 0.0)
        self.assertEqual(answer.score(self.cited, "NOTHING")["score"], 0.0)
        wrong_source = answer.score(self.cited, "La démo a été fixée au 15 novembre [1].")
        self.assertEqual(wrong_source["citations"], {"matched": 0, "found": 1, "expected": 1})
        half = answer.score(self.both, "Trois infirmières sont en congé [1].")
        self.assertEqual(half["citations"], {"matched": 1, "found": 1, "expected": 2})
        long = answer.score(self.cited, "La démo est le 15 novembre [2]. C'est décidé. Tout le monde est d'accord.")
        self.assertEqual(long["problems"], ["plus de deux phrases"])
        summary = answer.summarize([answer.score(e, answer.target_text(e["target"])) for e in SAMPLES["answer"]])
        self.assertEqual((summary["score"], summary["answered"], summary["abstained"], summary["citations"]), (1.0, 1.0, 1.0, 1.0))

    def test_a_plan_keeps_the_question_on_its_meeting(self):
        meetings = SAMPLES["minutes"]
        spec = answer.plan(1, 0, meetings)
        self.assertEqual(spec, answer.plan(1, 0, meetings))
        self.assertIn(spec["meeting"], [m["id"] for m in meetings])
        self.assertLessEqual(len(spec["supporting"]) + len(spec["distractors"]), answer.MAX_SOURCES)
        self.assertTrue(spec["answerable"] or spec["distractors"])

    def test_a_pasted_question(self):
        given = answer.read_input("[1] Lucas : Je prépare la démo.\n\nQuestion : Qui prépare la démo ?", "2026-11-06")
        self.assertEqual(given, {"question": "Qui prépare la démo ?",
                                 "passages": [{"day": "2026-11-06", "name": "Lucas", "text": "Je prépare la démo."}]})
        written = answer.user_prompt({"question": "Qui prépare la démo ?", "passages": [
            {"day": "2026-12-15", "name": "1", "text": "Je prépare la démo."},
            {"day": "2026-12-16", "name": None, "text": "On garde le violet."}]})
        self.assertEqual(answer.read_input(written, "2026-11-06")["passages"],
                         [{"day": "2026-12-15", "name": "1", "text": "Je prépare la démo."},
                          {"day": "2026-12-16", "name": None, "text": "On garde le violet."}])
        with self.assertRaises(ValueError):
            answer.read_input("[1] 2026-02-30 (monday): Je prépare la démo.\n\nQuestion : Qui ?")
        self.assertEqual(answer.read_target("NOTHING"), {"answer": None, "follow_ups": []})
        self.assertEqual(answer.truth_from(answer.read_target("Lucas la prépare [1].")), {"supporting": [1]})
        with self.assertRaises(ValueError):
            answer.read_target("Lucas la prépare.")


if __name__ == "__main__":
    unittest.main()
