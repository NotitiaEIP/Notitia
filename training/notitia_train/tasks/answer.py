"""The answer to a question about past meetings, asked and read exactly as the app's core does (core/src/search)."""

import random
import re
from datetime import date

from .checks import Check
from .minutes import WEEKDAYS
from .passages import MOST_SOURCES
from .text import f1, plain, sentences, stems

NAME = "answer"
TITLE = "Réponse avec sources"
ROLE = "Répond à une question à partir des passages retrouvés, en citant ses sources."
APP_FILE = "core/src/search/answer.rs"
APP_TEMPLATE = "INSTRUCTIONS"
MAX_NEW_TOKENS = 200

# Copied from the app's core, character for character: tests/test_tasks.py fails when the core changes it.
SYSTEM = (
    "You answer questions about meetings, in French, using only the numbered passages you are given.\n"
    "Write one or two short sentences. Right after the words a passage backs, put its number in square brackets: [1].\n"
    "If the passages do not answer the question, reply only with NOTHING.\n"
    "After the answer, add up to 2 short questions in French that the passages could also answer, one per line, "
    "each starting with FOLLOW-UP:"
)

FOLLOW_UP, NOTHING = "FOLLOW-UP:", "NOTHING"
MAX_SOURCES, MAX_FOLLOW_UPS = MOST_SOURCES, 2

METRICS = [
    ("score", "Note", "percent"),
    ("answered", "Répond", "percent"),
    ("abstained", "Se tait", "percent"),
    ("citations", "Sources", "percent"),
    ("format", "Format", "percent"),
    ("grounded", "Appui", "percent"),
]


# --- What the app sends and reads ------------------------------------------------------------

def _source(n, passage):
    """A passage after the day of its meeting, which tells the model the later of two that disagree."""
    day = date.fromisoformat(passage["day"])
    speaker = f", speaker {passage['name']}" if passage.get("name") else ""
    return f"[{n}] {day} ({WEEKDAYS[day.weekday()]}){speaker}: {passage['text']}\n"


def user_prompt(given):
    passages = "".join(_source(n, p) for n, p in enumerate(given["passages"], 1))
    return f"{passages}\nQuestion : {given['question']}"


def target_text(target):
    if not target.get("answer"):
        return NOTHING
    return "\n".join([target["answer"]] + [f"{FOLLOW_UP} {q}" for q in target.get("follow_ups") or []])


REASONING = re.compile(r"<think>[\s\S]*?</think>", re.I)
CITATION = re.compile(r"\[\s*\d+(?:\s*,\s*\d+)*\s*]")


def _split(reply):
    lines = [line.strip() for line in REASONING.sub("", reply).splitlines() if line.strip()]
    follow_ups = [line[len(FOLLOW_UP):].strip() for line in lines if line[:len(FOLLOW_UP)].upper() == FOLLOW_UP]
    body = " ".join(line for line in lines if line[:len(FOLLOW_UP)].upper() != FOLLOW_UP)
    return body, [q for q in follow_ups if q]


def parse(reply, passages):
    """What the app would show: None when it would say nothing was found, as for an answer that cites nothing."""
    body, follow_ups = _split(reply)
    cited = []
    for match in CITATION.finditer(body):
        for number in map(int, re.findall(r"\d+", match.group(0))):
            if 1 <= number <= passages and number not in cited:
                cited.append(number)
    if not cited:
        return None
    return {"text": re.sub(r"\s+([.,;])", r"\1", CITATION.sub("", body)).strip(), "cited": cited,
            "follow_ups": follow_ups[:MAX_FOLLOW_UPS]}


def format_problems(reply, passages):
    body, follow_ups = _split(reply)
    if body == NOTHING:
        # The app shows « nothing found » all the same; the prompt only asks for NOTHING alone.
        return ["NOTHING accompagné de questions de relance"] if follow_ups else []
    problems = []
    if NOTHING in body:
        problems.append("NOTHING accompagné d'autre chose")
    numbers = [int(n) for match in CITATION.finditer(body) for n in re.findall(r"\d+", match.group(0))]
    if not numbers:
        problems.append("aucune source citée")
    if any(not 1 <= n <= passages for n in numbers):
        problems.append("source citée qui n'existe pas")
    if len(sentences(CITATION.sub("", body))) > 2:
        problems.append("plus de deux phrases")
    if len(follow_ups) > MAX_FOLLOW_UPS:
        problems.append("plus de deux questions de relance")
    if any(not q.endswith("?") for q in follow_ups):
        problems.append("relance qui n'est pas une question")
    return problems


def problems(given, reply):
    return format_problems(reply, len(given["passages"]))


def title(example):
    """A few words to tell this example from the others in a list."""
    return example["input"]["question"]


# --- Marks -----------------------------------------------------------------------------------

def score(example, reply):
    given, expected = example["input"], example["target"]
    count = len(given["passages"])
    found, problems = parse(reply, count), format_problems(reply, count)
    answerable = bool(expected.get("answer"))
    result = {"format": not problems, "problems": problems, "answerable": answerable, "silent": found is None}
    if not answerable:
        result["score"] = float(found is None)
        return result
    if found is None:
        result["score"] = 0.0
        return result
    supporting = set(example["truth"]["supporting"])
    cited = set(found["cited"])
    backing = stems(" ".join(given["passages"][n - 1]["text"] for n in cited) + " " + given["question"])
    said = stems(found["text"])
    result["citations"] = {"matched": len(cited & supporting), "found": len(cited), "expected": len(supporting)}
    result["cited"], result["supporting"] = sorted(cited), sorted(supporting)
    # Shown, not marked: a faithful answer may well use words of its own.
    result["grounded"] = len(said & backing) / len(said) if said else 0.0
    result["score"] = (f1(len(cited & supporting), len(cited), len(supporting)) + float(result["format"])) / 2
    return result


CATEGORIES = {
    "repond_au_lieu_de_se_taire": "A répondu au lieu de se taire",
    "se_tait_au_lieu_de_repondre": "S'est tu au lieu de répondre",
    "source_fausse": "Source fausse",
    "source_oubliee": "Source oubliée",
    "format": "Format",
}


def categories(example, score):
    """How many errors of each kind one reply makes; only the kinds it makes."""
    cited = score.get("citations") or {"matched": 0, "found": 0, "expected": 0}
    found = {
        "repond_au_lieu_de_se_taire": int(not score["answerable"] and not score["silent"]),
        "se_tait_au_lieu_de_repondre": int(score["answerable"] and score["silent"]),
        "source_fausse": cited["found"] - cited["matched"],
        "source_oubliee": cited["expected"] - cited["matched"] if not score["silent"] else 0,
        "format": int(not score["format"]),
    }
    return {name: count for name, count in found.items() if count}


# More of one kind of question, for a model that gets it wrong: « run generate --focus ».
FOCUS = {"muettes": "Questions sans réponse", "deux_sources": "Réponses en deux passages"}
# The made-up questions that train a kind of error away.
CATEGORY_FOCUS = {"repond_au_lieu_de_se_taire": "muettes", "source_oubliee": "deux_sources"}
# A question written then answered again by a second model (measured on 14/11).
COST_PER_EXAMPLE = 0.0001


# --- Behaviour tests --------------------------------------------------------------------------

def _refs(numbers):
    refs = ", ".join(f"[{n}]" for n in numbers)
    return refs, len(numbers) > 1


def _silent_when_unanswerable(example, score):
    return [] if score["answerable"] else [(score["silent"], "a répondu alors que les passages ne répondent pas")]


def _answers_when_answerable(example, score):
    return [(not score["silent"], "s'est tu alors que les passages répondent")] if score["answerable"] else []


def _cites_only_backing(example, score):
    if not score["answerable"] or score["silent"]:
        return []
    refs, several = _refs([n for n in score["cited"] if n not in score["supporting"]])
    return [(not refs, f"a cité {refs}, qui {'ne répondent' if several else 'ne répond'} pas")]


def _cites_all_backing(example, score):
    if not score["answerable"] or score["silent"]:
        return []
    refs, _ = _refs([n for n in score["supporting"] if n not in score["cited"]])
    return [(not refs, f"n'a pas cité {refs}")]


def _app_format(example, score):
    return [(score["format"], ", ".join(score["problems"]))]


CHECKS = [
    Check("silent_when_unanswerable", "Se tait quand les passages ne répondent pas", True, _silent_when_unanswerable),
    Check("cites_only_backing", "Ne cite que des passages qui répondent", True, _cites_only_backing),
    Check("answers_when_answerable", "Répond quand les passages répondent", False, _answers_when_answerable),
    Check("cites_all_backing", "Cite tous les passages utiles", False, _cites_all_backing),
    Check("app_format", "Respecte le format de l'app", False, _app_format),
]


def summarize(scores):
    asked = [s for s in scores if s["answerable"]]
    unanswerable = [s for s in scores if not s["answerable"]]
    answered = [s for s in asked if not s["silent"]]

    def cited(field):
        return sum(s["citations"][field] for s in answered)

    return {
        "score": sum(s["score"] for s in scores) / len(scores),
        "answered": len(answered) / len(asked) if asked else None,
        "abstained": sum(s["silent"] for s in unanswerable) / len(unanswerable) if unanswerable else None,
        "citations": f1(cited("matched"), cited("found"), cited("expected")) if answered else None,
        "format": sum(s["format"] for s in scores) / len(scores),
        "grounded": sum(s["grounded"] for s in answered) / len(answered) if answered else None,
    }


# --- Questions written on meetings the data already holds ------------------------------------

TEACHER_SYSTEM = ("Tu écris des questions et des réponses sur des passages de réunions en français, pour entraîner "
                  "un modèle de recherche. Tu n'ajoutes jamais une information qui n'est pas dans les passages.")

TEACHER_REQUEST = """Voici des passages de réunions, numérotés.

{passages}
Écris en français :
- une question courte et naturelle, comme la poserait quelqu'un qui cherche une information dans ses réunions. {backing}, et aucun autre passage n'y répond ;
- la réponse en une ou deux phrases courtes, qui n'utilise que {these}. Juste après les mots qu'un passage appuie, mets son numéro entre crochets, par exemple [{first}] ;
- {follow_ups}

Réponds exactement sous cette forme, sans rien d'autre :
QUESTION: ...
REPONSE: ...
{follow_up_slots}"""

MIN_PASSAGE_WORDS = 8


def _dated(meeting):
    return [{**line, "day": meeting["input"]["day"], "meeting": meeting["id"]} for line in meeting["input"]["lines"]]


def _passage(line):
    # No name for a line whose voice is not told apart: the core then writes no speaker.
    return {"day": line["day"], "name": line.get("speaker"), "text": line["text"]}


def plan(seed, index, meetings, focus=None):
    """Which lines the question is about and which only look like it, drawn before the teacher writes anything.

    Without a focus, the draw is the one every earlier question was made from.
    """
    if focus is not None and focus not in FOCUS:
        raise ValueError(f"ciblage inconnu : {focus}")
    rng = random.Random(f"answer-{seed}-{index}" if focus is None else f"answer-{seed}-{focus}-{index}")
    meeting = rng.choice(meetings)
    # Not the first and last lines: « on commence », « merci à tous » answer no question worth asking.
    lines = [line for line in _dated(meeting)[1:-1] if len(line["text"].split()) >= MIN_PASSAGE_WORDS]
    if len(lines) < 4:
        raise ValueError("réunion trop courte pour en tirer des passages")
    marked = {item.get("at") for item in meeting["target"]["decisions"] + meeting["target"]["actions"]}
    key_lines = [n for n, line in enumerate(lines) if line["at"] in marked]
    first = rng.choice(key_lines) if key_lines and rng.random() < 0.6 else rng.randrange(len(lines))
    supporting = [first]
    if focus == "deux_sources":
        first = min(first, len(lines) - 2)
        supporting = [first, first + 1]
    elif rng.random() < 0.25 and first + 1 < len(lines):
        supporting.append(first + 1)

    near = [n for n in range(len(lines)) if all(abs(n - s) >= 3 for s in supporting)]
    others = [line for other in rng.sample(meetings, min(3, len(meetings))) if other["id"] != meeting["id"]
              for line in _dated(other) if len(line["text"].split()) >= MIN_PASSAGE_WORDS]
    answerable = rng.random() < 0.7
    if focus:
        answerable = focus == "deux_sources"
    wanted = rng.randint(0 if answerable else 1, MAX_SOURCES - len(supporting))
    distractors = []
    for _ in range(wanted):
        pool = [lines[n] for n in near] if (rng.random() < 0.6 or not others) and near else others
        choice = rng.choice(pool) if pool else None
        if choice and choice not in distractors:
            distractors.append(choice)
    if not answerable and not distractors:
        if focus == "muettes":
            raise ValueError("aucun passage pour une question sans réponse")
        answerable = True
    return {"meeting": meeting["id"], "supporting": [lines[n] for n in supporting], "distractors": distractors,
            "answerable": answerable, "follow_ups": rng.choice([0, 1, 1, 2]) if answerable else 0}


# --- The same question, with the passages the phone would find ---------------------------------

# A passage may answer when it holds this share of what the answer adds to the question. Failing that, this share of
# the question itself: less is let through when the right reply is to say nothing.
TOLD, ASKED, ASKED_SILENT = 1 / 3, 3 / 4, 1 / 2
ASKING = stems("qui que quoi quand où comment pourquoi combien quel quelle quels quelles est-ce")
# A user with few meetings has fewer than MAX_SOURCES passages: so do some examples.
FEWER = 0.1


def _share(words, held):
    return len(words & held) / len(words) if words else 0.0


def _may_answer(passage, question, answer, silent):
    asked, held = stems(question) - ASKING, stems(f"{passage['name'] or ''} {passage['text']}")
    told = stems(CITATION.sub("", answer or "")) - asked
    return _share(told, held) >= TOLD or _share(asked, held) >= (ASKED_SILENT if silent else ASKED)


def untold(words, passages, meeting):
    """The speakers `words` names that no passage says: only the name before a passage would tell them."""
    said = set(plain(" ".join(p["text"] for p in passages)).split())
    named = set(plain(words).split())
    speakers = {line["speaker"] for line in meeting["input"]["lines"] if line.get("speaker")}
    return sorted(name for name in speakers if set(plain(name).split()) <= named - said)


def on_phone(question, target, sources, nearby, shelf, rng, hidden=None):
    """(passages, supporting, target) as the core would ask it: whole passages, no name for who speaks, and the closest
    to the question beside those that answer.

    `sources` are the lines the answer cites, by number; `nearby`, lines known not to answer. Without an answer, the
    passages around `sources` are kept out, and `hidden` is what they answered. The names come back where the question
    or its answer, hidden or not, names a speaker nobody says aloud, as the core will write them once the voices have a
    name (E2): silent or not, so that a name in sight tells nothing of the reply.
    """
    answer, silent = target.get("answer"), not target.get("answer")
    held = {n: shelf.holding(line["meeting"], line["at"]) for n, line in sources.items()}
    named = any(untold(f"{question} {answer or hidden or ''}", held.values(), shelf.meetings[line["meeting"]])
                for line in sources.values())
    if named:
        held = {n: shelf.holding(line["meeting"], line["at"], named=True) for n, line in sources.items()}
    # The passage before and the one after often go on about the same thing.
    around = [p for source in held.values() for p in shelf.around(source, named)] if silent else []
    chosen = [] if silent else [p for n, p in enumerate(held.values()) if p not in list(held.values())[:n]]

    def take(offered):
        for passage in offered:
            if len(chosen) == MAX_SOURCES:
                break
            if passage not in chosen + around and not _may_answer(passage, question, hidden or answer, silent):
                chosen.append(passage)
    take(shelf.holding(line["meeting"], line["at"], named) for line in nearby if line["meeting"] in shelf.meetings)
    if not chosen or rng.random() >= FEWER:
        take(shelf.closest(question, named))
        # The core always finds passages, however far from the question.
        take(shelf.any(rng, named))
    if not chosen:
        raise ValueError("aucun passage pour cette question")
    # The core puts the closest first: where the answer stands would then give it away.
    rng.shuffle(chosen)
    passages = [{key: p[key] for key in ("day", "name", "text")} for p in chosen]
    if silent:
        return passages, [], {"answer": None, "follow_ups": []}
    numbers = {n: chosen.index(p) + 1 for n, p in held.items()}
    follow_ups = [q for q in target.get("follow_ups") or [] if _answered_by(q, passages, shelf, sources, named)]
    return passages, sorted(set(numbers.values())), {"answer": renumbered(answer, numbers), "follow_ups": follow_ups}


def _answered_by(question, passages, shelf, sources, named):
    """Whether a follow-up still has its passage, and names nobody the passages leave unnamed."""
    if not named and any(untold(question, passages, shelf.meetings[line["meeting"]]) for line in sources.values()):
        return False
    return any(_share(stems(question) - ASKING, stems(p["text"])) >= ASKED_SILENT for p in passages)


def renumbered(answer, numbers):
    """The answer with its sources under their new numbers; a number that is no longer there loses its citation."""
    def moved(match):
        kept = list(dict.fromkeys(numbers[n] for n in map(int, re.findall(r"\d+", match.group(0))) if n in numbers))
        return f"[{', '.join(map(str, kept))}]" if kept else ""
    return re.sub(r"\s+([.,;])", r"\1", CITATION.sub(moved, answer))


def make_example(gateway, teacher, seed, index, corpus, focus=None):
    """One question written on known lines, asked again of a second model as the phone would: sure only when both agree."""
    spec = plan(seed, index, corpus["minutes"], focus)
    shown = [(line, True) for line in spec["supporting"]] + [(line, False) for line in spec["distractors"]]
    random.Random(f"answer-order-{seed}-{index}").shuffle(shown)
    passages = [_passage(line) for line, _ in shown]
    supporting = [n for n, (_, backs) in enumerate(shown, 1) if backs]

    numbers = " et ".join(f"[{n}]" for n in supporting)
    several = len(supporting) > 1
    request = TEACHER_REQUEST.format(
        passages="".join(f"[{n}] {p['name'] or 'Quelqu’un'} : {p['text']}\n" for n, p in enumerate(passages, 1)),
        backing=f"Les passages {numbers} y répondent ensemble" if several else f"Le passage {numbers} y répond",
        these=f"les passages {numbers}" if several else f"le passage {numbers}",
        first=supporting[0],
        follow_ups=(f"{spec['follow_ups']} autre(s) question(s) courte(s) auxquelles les passages répondent aussi."
                    if spec["follow_ups"] else "aucune question de relance."),
        follow_up_slots="\n".join(["RELANCE: ..."] * spec["follow_ups"]))
    reply = gateway.chat(teacher["model"], [{"role": "system", "content": TEACHER_SYSTEM},
                                            {"role": "user", "content": request}], temperature=0.7)
    fields = re.findall(r"^\s*(QUESTION|REPONSE|RELANCE)\s*:\s*(.+?)\s*$", reply, re.M)
    question = next((value for key, value in fields if key == "QUESTION"), None)
    answer = next((value for key, value in fields if key == "REPONSE"), None)
    if not question or not answer:
        raise ValueError("réponse du professeur sans question ou sans réponse")
    follow_ups = [value for key, value in fields if key == "RELANCE"][:MAX_FOLLOW_UPS]

    problems = []
    written = parse(answer, len(passages))
    if written is None or set(written["cited"]) != set(supporting):
        problems.append("la réponse du professeur ne cite pas exactement les passages prévus")
    # Unanswerable, the question stays and the passages that answered it go: the right reply is now to say nothing.
    target = {"answer": answer if spec["answerable"] else None, "follow_ups": follow_ups}
    lines = [line for line, _ in shown]
    passages, supporting, target = on_phone(
        question, target, {n: lines[n - 1] for n in supporting}, spec["distractors"],
        corpus["shelves"][spec["meeting"]], random.Random(f"answer-phone-{seed}-{index}"), hidden=answer)
    example = {
        "id": f"answer-syn-{seed}-{index:05d}",
        "task": NAME,
        "origin": "synthetic",
        "input": {"question": question, "passages": passages},
        "target": target,
        "truth": {"supporting": supporting},
        # The store keeps a question on the same side, training or test, as its meeting.
        "meta": {"meeting": spec["meeting"]},
    }
    problems += format_problems(target_text(target), len(passages))
    if not problems:
        second = gateway.chat(teacher["verifier"], [{"role": "system", "content": SYSTEM},
                                                    {"role": "user", "content": user_prompt(example["input"])}],
                              temperature=0)
        problems = disagreements(example, second)
    example["status"] = "review" if problems else "ok"
    example["checks"] = {"problems": problems}
    return example


def disagreements(example, reply):
    found = parse(reply, len(example["input"]["passages"]))
    supporting = set(example["truth"]["supporting"])
    if not supporting:
        return [] if found is None else ["le vérificateur trouve une réponse dans les passages restants"]
    if found is None:
        return ["le vérificateur ne trouve pas de réponse dans les passages"]
    # Citing one of the two passages that answer is a short answer, not a wrong example; a passage meant as a
    # distraction that answers too is one.
    if not set(found["cited"]) <= supporting:
        return [f"le vérificateur cite {sorted(found['cited'])} au lieu de {sorted(supporting)}"]
    return []


# --- Questions that come from elsewhere ------------------------------------------------------

CORE_PASSAGE = re.compile(r"\s*\[\d+\]\s*(\d{4}-\d{2}-\d{2})\s*\(\w+\)(?:\s*,\s*speaker\s+([^:]+?))?\s*:\s*(.+)")
HAND_PASSAGE = re.compile(r"\s*\[\d+\]\s*([^:]+?)\s*:\s*(.+)")


def _day(text):
    try:
        return date.fromisoformat(text).isoformat()
    except ValueError:
        raise ValueError(f"jour impossible : {text}") from None


def read_input(text, day=None):
    """Passages as the core writes them, « [1] 2026-11-06 (friday), speaker Prénom: … », or by hand, « [1] Prénom : … »,
    said on `day`; then « Question : … »."""
    day = _day(day) if day else date.today().isoformat()
    passages = []
    for line in text.splitlines():
        if core := CORE_PASSAGE.fullmatch(line):
            on, name, words = core.groups()
            passages.append({"day": _day(on), "name": name and name.strip(), "text": words.strip()})
        elif hand := HAND_PASSAGE.fullmatch(line):
            passages.append({"day": day, "name": hand.group(1).strip(), "text": hand.group(2).strip()})
    question = re.search(r"^\s*Question\s*:\s*(.+)$", text, re.M | re.I)
    if not passages or not question:
        raise ValueError("il faut des passages « [1] 2026-11-06 (friday), speaker Prénom: … » ou « [1] Prénom : … », "
                         "puis une ligne « Question : … »")
    return {"question": question.group(1).strip(), "passages": passages[:MAX_SOURCES]}


def read_target(text, given=None):
    body, follow_ups = _split(text)
    if body == NOTHING:
        return {"answer": None, "follow_ups": []}
    if not CITATION.search(body):
        raise ValueError("la réponse doit citer au moins un passage, par exemple [1]")
    return {"answer": body, "follow_ups": follow_ups[:MAX_FOLLOW_UPS]}


def truth_from(target):
    """The passages a hand-written answer cites: its sources, for lack of a plan."""
    cited = CITATION.finditer(target.get("answer") or "")
    return {"supporting": sorted({int(n) for match in cited for n in re.findall(r"\d+", match.group(0))})}
