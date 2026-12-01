"""The minutes of a meeting, asked and read exactly as the app's core does (core/src/minutes)."""

import calendar
import random
import re
from datetime import date, timedelta

from .checks import Check
from .text import align, f1, plain, similarity, unsourced_names

NAME = "minutes"
TITLE = "Compte rendu"
ROLE = "Écrit le résumé, les décisions et les actions d'une réunion."
APP_FILE = "core/src/minutes/prompt.rs"
APP_TEMPLATE = "instructions"
# The whole meeting in one call: the core adds a sentence only for one part of a longer meeting.
APP_FILLS = {"scope": ""}
MAX_NEW_TOKENS = 500

# Copied from the app's core, character for character: tests/test_tasks.py fails when the core changes it.
SYSTEM = (
    "You write the minutes of a meeting, in French, from its transcript. Each transcript line starts with its time.\n"
    "Keep only what was actually said: never make up a decision, a task, a name or a date.\n"
    "The speakers are not identified: name the person in charge of a task only if the transcript names them.\n"
    "Reply only with these lines, and nothing else:\n"
    "SUMMARY: two or three sentences on what the meeting was about.\n"
    "DECISION: decision | time of the transcript line where it was taken, as written at its start\n"
    "One DECISION: line per decision taken. If nothing was decided, write exactly: DECISION: -\n"
    "ACTION: task | first name of the person in charge, or - | due date as YYYY-MM-DD, or - | time of the "
    "transcript line where it was agreed, as written at its start, or -\n"
    "One ACTION: line per task someone agreed to do. If there is none, write exactly: ACTION: -"
)

SUMMARY, DECISION, ACTION, NONE = "SUMMARY:", "DECISION:", "ACTION:", "-"
# After a task: who is in charge, by when, and the time of the line where it was agreed.
ACTION_FIELDS = 3
WEEKDAYS = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]

METRICS = [
    ("score", "Note", "percent"),
    ("format", "Format", "percent"),
    ("actions", "Actions", "percent"),
    ("decisions", "Décisions", "percent"),
    ("owners", "Responsables", "percent"),
    ("dues", "Dates", "percent"),
    ("invented", "En trop", "fewer"),
    ("trapped", "Pièges", "fewer"),
]


# --- What the app sends and reads ------------------------------------------------------------

def timer(seconds):
    seconds = max(0, int(seconds))
    hours, minutes, seconds = seconds // 3600, seconds % 3600 // 60, seconds % 60
    return f"{hours}:{minutes:02d}:{seconds:02d}" if hours else f"{minutes:02d}:{seconds:02d}"


def _said(line):
    """What a transcript line says, as the core reads it: a failed or blank line says nothing."""
    return (line.get("text") or "").strip()


def user_prompt(given):
    day = date.fromisoformat(given["day"])
    lines = "".join(f"[{timer(line['at'])}] {_said(line)}\n" for line in given["lines"] if _said(line))
    return f"Meeting of {day} ({WEEKDAYS[day.weekday()]}).\n\n{lines}"


def _time(at):
    return NONE if at is None else timer(at)


def target_text(target):
    lines = [f"{SUMMARY} {target['summary']}"]
    lines += [f"{DECISION} {d['text']} | {_time(d.get('at'))}" for d in target["decisions"]] or [f"{DECISION} {NONE}"]
    lines += [f"{ACTION} {a['text']} | {a.get('owner') or NONE} | {a.get('due') or NONE} | {_time(a.get('at'))}"
              for a in target["actions"]] or [f"{ACTION} {NONE}"]
    return "\n".join(lines)


# A reasoning cut by the length of the reply hides all that follows, as in the core.
REASONING = re.compile(r"<think>[\s\S]*?(?:</think>|\Z)", re.I)
LETTER = r"[^\W\d_]"
# The core's `nothing_said`: what a model writes for an empty list despite the instructions.
NOTHING_SAID = re.compile(
    rf"^(-|none|n/?a|néant|rien|aucune?|pas de|pas d['’]\s*{LETTER}+)\.?$|"
    rf"^(aucune?|pas de|pas d['’])\s*(décision|action|tâche)s?(\s+{LETTER}+)?"
    r"(\s+(n['’](a|ont|est|sont)|ne\s|prises?|retenues?|identifiées?|définies?|attribuées?|à signaler)\b.*)?\.?$",
    re.I,
)
ISO_DATE = re.compile(r"\d{4}-\d{2}-\d{2}")


def _date(text):
    if not ISO_DATE.fullmatch(text):
        return None
    try:
        return date.fromisoformat(text).isoformat()
    except ValueError:
        return None


def _second(text):
    """The second a model names, read as the core reads it: 00:05, 0:05, [00:05], 1:02:03; None for anything else."""
    fields = text.strip().lstrip("[").rstrip("]").strip().split(":")
    if not all(field.isascii() and field.isdigit() and len(field) <= 2 for field in fields):
        return None
    numbers = [int(field) for field in fields]
    if len(numbers) == 2:
        numbers.insert(0, 0)
    elif len(numbers) != 3 or numbers[1] >= 60:
        return None
    hours, minutes, seconds = numbers
    return (hours * 60 + minutes) * 60 + seconds if seconds < 60 else None


def _line_at(time, lines):
    """The second of the line a time points to; None when it points to no line that says something."""
    second = _second(time)
    return second if second is not None and any(line["at"] == second and _said(line) for line in lines) else None


def _decision(fields, lines):
    # Kept only with the time of the line where it was taken: a made-up decision has no line to point to.
    text, bar, time = fields.rpartition("|")
    text = text.strip()
    at = _line_at(time, lines) if bar and text and not NOTHING_SAID.fullmatch(text) else None
    return None if at is None else {"text": text, "at": at}


def _action(fields, lines):
    # A task may hold a bar of its own: the asked fields are always the last ones.
    parts = [part.strip() for part in fields.split("|")]
    cut = max(len(parts) - ACTION_FIELDS, 1)
    text, asked = " | ".join(parts[:cut]), parts[cut:] + [NONE] * ACTION_FIELDS
    if not text or NOTHING_SAID.fullmatch(text):
        return None
    owner, due, time = (None if field in ("", NONE) else field for field in asked[:ACTION_FIELDS])
    return {"text": text, "owner": owner, "due": _date(due or ""), "at": _line_at(time or "", lines)}


def _expected_lines(reply):
    for line in REASONING.sub("", reply).splitlines():
        line = line.strip().lstrip("-*• ")
        for key in (SUMMARY, DECISION, ACTION):
            if line[:len(key)].upper() == key:
                yield key, line[len(key):]
                break
        else:
            yield None, line


def parse(reply, lines):
    """What the app would show for this reply: {summary, decisions, actions}. `lines`: the transcript, where a time points."""
    summary, decisions, actions = [], [], []
    for key, rest in _expected_lines(reply):
        if key == SUMMARY:
            summary.append(rest.strip())
        elif key == DECISION:
            decisions.append(_decision(rest, lines))
        elif key == ACTION:
            actions.append(_action(rest, lines))
    return {
        "summary": " ".join(s for s in summary if s and s != NONE),
        "decisions": [d for d in decisions if d],
        "actions": [a for a in actions if a],
    }


def _time_problem(time, lines):
    if time == NONE:
        return None
    if _second(time) is None:
        return "heure illisible"
    if lines is not None and _line_at(time, lines) is None:
        return "heure qui ne renvoie à aucune ligne"
    return None


def format_problems(reply, lines=None):
    """Why a reply strays from the asked format, even where the app's parser forgives it. With `lines`, the times too."""
    problems, seen = [], {SUMMARY: 0, DECISION: 0, ACTION: 0}
    for key, rest in _expected_lines(reply):
        if key is None:
            if rest:
                problems.append("ligne hors format")
            continue
        seen[key] += 1
        if rest.strip() == NONE:
            continue
        parts = [part.strip() for part in rest.split("|")]
        if key == DECISION:
            # The time is what keeps a decision: the core drops one without it.
            problems.append("décision sans son heure" if len(parts) != 2 else _time_problem(parts[1], lines))
        elif key == ACTION:
            if len(parts) != 1 + ACTION_FIELDS:
                problems.append("action sans ses quatre champs")
                continue
            if parts[2] != NONE and not _date(parts[2]):
                problems.append("date qui n'est pas AAAA-MM-JJ")
            problems.append(_time_problem(parts[3], lines))
    if seen[SUMMARY] != 1:
        problems.append("il faut une ligne SUMMARY, et une seule")
    # The app shows the summary as it comes: one in English is as wrong as a missing one.
    if any(key == SUMMARY and ENGLISH.search(rest) for key, rest in _expected_lines(reply)):
        problems.append("résumé en anglais")
    problems += [f"aucune ligne {key}" for key in (DECISION, ACTION) if not seen[key]]
    return sorted({problem for problem in problems if problem})


def problems(given, reply):
    return format_problems(reply, given["lines"])


def title(example):
    """A few words to tell this example from the others in a list."""
    meta = example.get("meta") or {}
    if meta.get("meeting"):
        return f"{meta['meeting'].capitalize()}, {meta.get('domain', '')}".rstrip(", ")
    return example["input"]["lines"][0]["text"][:70]


# --- Marks -----------------------------------------------------------------------------------

DECISION_THRESHOLD = 0.3
ACTION_THRESHOLD = 0.35
TRAP_THRESHOLD = 0.3


def _same(a, b):
    return bool(a) and bool(b) and plain(a) == plain(b)


def _action_likeness(found, expected):
    text = similarity(found["text"], expected["text"])
    # Same owner and same date are not enough: two tasks of one person would be mixed up.
    if text < 0.15:
        return 0.0
    return text + 0.2 * _same(found.get("owner"), expected.get("owner")) + 0.2 * _same(found.get("due"), expected.get("due"))


def score(example, reply):
    lines = example["input"]["lines"]
    found, expected = parse(reply, lines), example["target"]
    problems = format_problems(reply, lines)
    decisions = align(found["decisions"], expected["decisions"],
                      lambda f, e: similarity(f["text"], e["text"]), DECISION_THRESHOLD)
    actions = align(found["actions"], expected["actions"], _action_likeness, ACTION_THRESHOLD)

    def wrong(field):
        return [j for i, j in actions
                if plain(found["actions"][i].get(field) or "") != plain(expected["actions"][j].get(field) or "")]

    # A date written where none was said is an invention; a said date computed wrong is a mistake.
    dues_invented = [j for j in wrong("due") if not expected["actions"][j].get("due")]
    invented_decisions = [found["decisions"][i]["text"] for i in range(len(found["decisions"]))
                          if i not in {p[0] for p in decisions}]
    invented_actions = [found["actions"][i]["text"] for i in range(len(found["actions"])) if i not in {p[0] for p in actions}]
    invented = invented_decisions + invented_actions
    missed = ([expected["decisions"][j]["text"] for j in range(len(expected["decisions"])) if j not in {p[1] for p in decisions}]
              + [expected["actions"][j]["text"] for j in range(len(expected["actions"])) if j not in {p[1] for p in actions}])
    traps = (example.get("truth") or {}).get("traps") or []
    trapped = sorted({trap["kind"] for trap in traps for text in invented
                      if similarity(text, trap["text"]) >= TRAP_THRESHOLD})

    result = {
        "format": not problems,
        "problems": problems,
        "decisions": {"found": len(found["decisions"]), "expected": len(expected["decisions"]), "matched": len(decisions)},
        "actions": {"found": len(found["actions"]), "expected": len(expected["actions"]), "matched": len(actions)},
        # `wrong` lists the expected actions concerned, by their place in the reference.
        "owners": {"right": len(actions) - len(wrong("owner")), "of": len(actions), "wrong": wrong("owner")},
        "dues": {"right": len(actions) - len(wrong("due")), "of": len(actions),
                 "wrong": [j for j in wrong("due") if j not in dues_invented], "invented": dues_invented},
        "matched": {"actions": sorted(j for _, j in actions), "decisions": sorted(j for _, j in decisions)},
        # What the reply wrote for each expected action it found, so a test can say what went wrong.
        "written": [{"expected": j, "owner": found["actions"][i].get("owner"), "due": found["actions"][i].get("due")}
                    for i, j in sorted(actions, key=lambda pair: pair[1])],
        "invented_actions": invented_actions,
        "invented_decisions": invented_decisions,
        "invented": invented,
        "missed": missed,
        "trapped": trapped,
        "names": unsourced_names(reply_text(found), user_prompt(example["input"])),
    }
    parts = [float(result["format"]),
             f1(len(actions), len(found["actions"]), len(expected["actions"])),
             f1(len(decisions), len(found["decisions"]), len(expected["decisions"]))]
    parts += [result[field]["right"] / len(actions) for field in ("owners", "dues") if actions]
    result["score"] = sum(parts) / len(parts)
    return result


TRAP_LABELS = {
    "proposition_refusee": "idée refusée prise pour une décision",
    "decision_reportee": "décision reportée prise pour une décision",
    "deja_fait": "tâche déjà faite prise pour une action",
    "souhait_sans_volontaire": "« il faudrait » pris pour une action",
    "absent_cite": "absent cité pris pour un responsable",
    "date_passee": "date passée prise pour une échéance",
}

CATEGORIES = {
    "dates_fausses": "Dates mal calculées",
    "dates_inventees": "Dates inventées",
    "actions_inventees": "Actions inventées",
    "decisions_inventees": "Décisions inventées",
    "actions_oubliees": "Actions oubliées",
    "decisions_oubliees": "Décisions oubliées",
    "responsables_faux": "Responsables faux",
    **{f"piege_{kind}": f"Piège : {label}" for kind, label in TRAP_LABELS.items()},
    "noms_absents": "Noms absents de la réunion",
    "format": "Format",
    "anglais": "Résumé en anglais",
}


def _trap_kind(text, traps):
    return next((trap["kind"] for trap in traps if similarity(text, trap["text"]) >= TRAP_THRESHOLD), None)


def categories(example, score):
    """How many errors of each kind one reply makes; only the kinds it makes."""
    traps = (example.get("truth") or {}).get("traps") or []
    found = {
        "dates_fausses": len(score["dues"]["wrong"]),
        "dates_inventees": len(score["dues"]["invented"]),
        "responsables_faux": len(score["owners"]["wrong"]),
        "actions_oubliees": score["actions"]["expected"] - score["actions"]["matched"],
        "decisions_oubliees": score["decisions"]["expected"] - score["decisions"]["matched"],
        "noms_absents": len(score["names"]),
        "format": int(any(p != "résumé en anglais" for p in score["problems"])),
        "anglais": int("résumé en anglais" in score["problems"]),
    }
    # An extra item that a planned trap explains counts as that trap, not as a plain invention.
    for group, key in ((score["invented_actions"], "actions_inventees"), (score["invented_decisions"], "decisions_inventees")):
        for text in group:
            kind = _trap_kind(text, traps)
            name = f"piege_{kind}" if kind else key
            found[name] = found.get(name, 0) + 1
    return {name: count for name, count in found.items() if count}


# The made-up meetings that train a kind of error away.
CATEGORY_FOCUS = {
    "dates_fausses": "dates",
    "dates_inventees": "floues",
    "responsables_faux": "anonymes",
    "actions_inventees": "vide",
    "decisions_inventees": "vide",
    "decisions_oubliees": "decisions",
    **{f"piege_{kind}": f"pieges:{kind}" for kind in TRAP_LABELS},
}


# --- Behaviour tests --------------------------------------------------------------------------

def _quoted(texts):
    return ", ".join(f"« {text} »" for text in texts)


def _no_invented(kind):
    def cases(example, score):
        traps = (example.get("truth") or {}).get("traps") or []
        # Traps have tests of their own: an invention that a trap explains is counted there.
        made_up = [text for text in score[f"invented_{kind}"] if not _trap_kind(text, traps)]
        return [(not made_up, f"a inventé {_quoted(made_up)}")]
    return cases


def _found_actions(example, score, keep):
    """(expected action, what the reply wrote for it), for each expected action the reply found and `keep` selects."""
    actions = example["target"]["actions"]
    return [(actions[w["expected"]], w) for w in score["written"] if keep(actions[w["expected"]])]


def _anonymous_owner(example, score):
    return [(not w["owner"], f"a écrit {w['owner']} comme responsable de « {a['text']} »")
            for a, w in _found_actions(example, score, lambda a: not a.get("owner"))]


def _no_date_when_vague(example, score):
    return [(not w["due"], f"a écrit {w['due']} pour « {a['text']} »")
            for a, w in _found_actions(example, score, lambda a: not a.get("due"))]


def _named_owner(example, score):
    return [(plain(w["owner"] or "") == plain(a["owner"]),
             f"a écrit {w['owner'] or 'aucun responsable'} au lieu de {a['owner']} pour « {a['text']} »")
            for a, w in _found_actions(example, score, lambda a: a.get("owner"))]


def _right_date(example, score):
    return [(plain(w["due"] or "") == plain(a["due"]),
             f"a écrit {w['due'] or 'aucune date'} au lieu de {a['due']} pour « {a['text']} »")
            for a, w in _found_actions(example, score, lambda a: a.get("due"))]


def _every(kind):
    def cases(example, score):
        return [(j in score["matched"][kind], f"a oublié « {item['text']} »")
                for j, item in enumerate(example["target"][kind])]
    return cases


def _no_absent_name(example, score):
    return [(not score["names"], f"a écrit {', '.join(score['names'])}, absent de la réunion")]


def _app_format(example, score):
    wrong = [p for p in score["problems"] if p != "résumé en anglais"]
    return [(not wrong, ", ".join(wrong))]


def _french_summary(example, score):
    return [("résumé en anglais" not in score["problems"], "a écrit le résumé en anglais")]


def _trap(kind):
    def cases(example, score):
        traps = [t for t in (example.get("truth") or {}).get("traps") or [] if t["kind"] == kind]
        found = []
        for trap in traps:
            taken = [text for text in score["invented"] if similarity(text, trap["text"]) >= TRAP_THRESHOLD]
            found.append((not taken, f"{TRAP_LABELS[kind]} : {_quoted(taken)}"))
        return found
    return cases


TRAP_CHECKS = {
    "proposition_refusee": "Une idée refusée n'est pas une décision",
    "decision_reportee": "Une décision reportée n'est pas une décision",
    "deja_fait": "Une tâche déjà faite n'est pas une action",
    "souhait_sans_volontaire": "Un « il faudrait » sans volontaire n'est pas une action",
    "absent_cite": "Un absent cité ne reçoit pas de tâche",
    "date_passee": "Une date passée n'est pas une échéance",
}

CHECKS = [
    Check("no_invented_action", "N'invente aucune action", True, _no_invented("actions")),
    Check("no_invented_decision", "N'invente aucune décision", True, _no_invented("decisions")),
    Check("anonymous_owner", "Un volontaire anonyme n'a pas de responsable", True, _anonymous_owner),
    Check("no_date_when_vague", "Une échéance floue ou absente ne donne pas de date", True, _no_date_when_vague),
    Check("no_absent_name", "N'écrit aucun nom absent de la réunion", True, _no_absent_name),
    *(Check(f"trap_{kind}", label, True, _trap(kind)) for kind, label in TRAP_CHECKS.items()),
    Check("named_owner", "Retrouve le responsable nommé", False, _named_owner),
    Check("right_date", "Une échéance dite donne la bonne date", False, _right_date),
    Check("every_action", "Retrouve chaque action", False, _every("actions")),
    Check("every_decision", "Retrouve chaque décision", False, _every("decisions")),
    Check("app_format", "Respecte le format de l'app", False, _app_format),
    Check("french_summary", "Écrit le résumé en français", False, _french_summary),
]


def reply_text(parsed):
    return " . ".join([parsed["summary"]] + [d["text"] for d in parsed["decisions"]]
                      + [f"{a['text']} . {a.get('owner') or ''}" for a in parsed["actions"]])


def summarize(scores):
    def total(group, field):
        return sum(s[group][field] for s in scores)

    def share(group):
        return total(group, "right") / total(group, "of") if total(group, "of") else None

    count = len(scores)
    return {
        "score": sum(s["score"] for s in scores) / count,
        "format": sum(s["format"] for s in scores) / count,
        "actions": f1(total("actions", "matched"), total("actions", "found"), total("actions", "expected")),
        "decisions": f1(total("decisions", "matched"), total("decisions", "found"), total("decisions", "expected")),
        "owners": share("owners"),
        "dues": share("dues"),
        "invented": sum(len(s["invented"]) for s in scores) / count,
        "trapped": sum(len(s["trapped"]) for s in scores) / count,
    }


# --- Made-up meetings whose right answer is known --------------------------------------------

SCENARIOS = [
    ("ressources humaines", ["entretien annuel", "point recrutement", "préparation d'un plan de formation"]),
    ("cabinet d'avocats", ["point sur un dossier client", "réunion d'associés", "préparation d'une audience"]),
    ("clinique", ["staff hebdomadaire de service", "organisation des plannings", "point qualité et sécurité"]),
    ("startup", ["point produit", "rétrospective de sprint", "préparation d'une levée de fonds"]),
    ("école", ["conseil pédagogique", "réunion parents-professeurs", "préparation d'un projet de classe"]),
    ("association", ["assemblée du bureau", "organisation d'un événement", "point trésorerie"]),
    ("commerce", ["réunion client", "point commercial mensuel", "négociation avec un fournisseur"]),
    ("informatique", ["point d'incident", "choix d'un outil", "revue de projet"]),
    ("collectivité", ["commission travaux", "préparation d'un conseil municipal", "réunion avec des habitants"]),
    ("industrie", ["point sécurité d'atelier", "planification de production", "revue fournisseurs"]),
]

PEOPLE = [
    "Karim", "Sophie", "Lucas", "Inès", "Thomas", "Camille", "Nadia", "Julien", "Élodie", "Mehdi", "Claire",
    "Antoine", "Léa", "Yanis", "Marion", "Hugo", "Fatou", "Paul", "Chloé", "Romain", "Sarah", "Vincent", "Amélie",
    "Bastien", "Laure", "Olivier", "Manon", "Nicolas", "Aïcha", "Quentin", "Hélène", "Samir", "Margaux", "Kevin",
]

FRENCH_DAYS = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"]
FRENCH_MONTHS = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre",
                 "novembre", "décembre"]
VAGUE_DUES = ["la semaine prochaine", "dès que possible", "bientôt", "dans les prochains jours",
              "d'ici la prochaine réunion", "rapidement"]

# What the model must not take for a decision or a task.
TRAPS = {
    "proposition_refusee": "{who} propose quelque chose, les autres refusent et l'idée est abandonnée",
    "decision_reportee": "on discute d'un choix à faire, puis {who} remet la décision à une autre réunion : rien n'est décidé",
    "deja_fait": "{who} raconte une tâche déjà terminée : il ne reste rien à faire",
    "souhait_sans_volontaire": "{who} dit qu'il faudrait faire quelque chose, personne ne se propose et on passe à autre chose",
    "absent_cite": "{who} parle du travail de {absent}, un collègue absent ; aucune tâche n'est confiée à {absent} ni à personne",
    "date_passee": "{who} raconte un événement passé en citant sa date ; ce n'est pas une échéance",
}


def french_day(day):
    return f"{FRENCH_DAYS[day.weekday()]} {day.day if day.day > 1 else '1er'} {FRENCH_MONTHS[day.month - 1]} {day.year}"


def precise_due(day, rng):
    """A deadline as someone says it, and the date it means: the code knows it, the model has to work it out."""
    kind = rng.choice(["tomorrow", "weekday", "weekday", "next_week", "day_month", "day_month", "in_days", "in_weeks",
                       "month_end"])
    if kind == "tomorrow":
        return _shift(day, *rng.choice([("demain", 1), ("après-demain", 2)]))
    if kind == "weekday":
        ahead = rng.randint(2, 6)
        return FRENCH_DAYS[(day.weekday() + ahead) % 7], (day + timedelta(days=ahead)).isoformat()
    if kind == "next_week":
        target = day - timedelta(days=day.weekday()) + timedelta(days=7 + rng.randint(0, 4))
        return f"{FRENCH_DAYS[target.weekday()]} de la semaine prochaine", target.isoformat()
    if kind == "day_month":
        target = day + timedelta(days=rng.randint(3, 40))
        return f"le {target.day if target.day > 1 else '1er'} {FRENCH_MONTHS[target.month - 1]}", target.isoformat()
    if kind == "in_days":
        return _shift(day, *rng.choice([("dans trois jours", 3), ("dans quatre jours", 4), ("dans dix jours", 10)]))
    if kind == "in_weeks":
        return _shift(day, *rng.choice([("dans une semaine", 7), ("dans deux semaines", 14), ("dans trois semaines", 21)]))
    last = day.replace(day=calendar.monthrange(day.year, day.month)[1])
    if (last - day).days < 5:
        return _shift(day, "dans une semaine", 7)
    return "avant la fin du mois", last.isoformat()


def _shift(day, said, days):
    return said, (day + timedelta(days=days)).isoformat()


TRAP_NAMES = {
    "proposition_refusee": "idée refusée",
    "decision_reportee": "décision reportée",
    "deja_fait": "tâche déjà faite",
    "souhait_sans_volontaire": "« il faudrait » sans volontaire",
    "absent_cite": "absent cité",
    "date_passee": "date passée",
}
# More of one kind of moment, for a model that gets it wrong: « run generate --focus ».
FOCUS = {
    "dates": "Échéances précises",
    "floues": "Échéances floues ou absentes",
    "anonymes": "Volontaires sans prénom",
    "decisions": "Plusieurs décisions",
    "vide": "Rien de décidé ni de promis",
    **{f"pieges:{kind}": f"Piège : {name}" for kind, name in TRAP_NAMES.items()},
}
# What a meeting costs, written block by block and read again by two models (measured on 14/11).
COST_PER_EXAMPLE = 0.0009


def _draw_action(rng, people, day, focus):
    who = rng.choice(people)
    # Named by someone else, or a volunteer who only says « je »: the app cannot tell who that is.
    asker = rng.choice([p for p in people if p != who]) if rng.random() < 0.6 else None
    if focus == "anonymes":
        asker = None
    due = rng.random()
    if focus == "dates":
        said, iso = precise_due(day, rng)
    elif focus == "floues":
        said, iso = (rng.choice(VAGUE_DUES), None) if due < 0.5 else (None, None)
    else:
        said, iso = precise_due(day, rng) if due < 0.45 else (rng.choice(VAGUE_DUES), None) if due < 0.65 else (None, None)
    return {"who": who, "asker": asker, "owner": who if asker else None, "due_said": said, "due": iso}


def skeleton(seed, index, focus=None):
    """What must happen in the meeting and who does it, drawn before a single word is written.

    Without a focus, the draw is the one every earlier example was made from; a focus draws other meetings, rich in
    the moment it names.
    """
    if focus is not None and focus not in FOCUS:
        raise ValueError(f"ciblage inconnu : {focus}")
    rng = random.Random(f"minutes-{seed}-{index}" if focus is None else f"minutes-{seed}-{focus}-{index}")
    domain, meetings = rng.choice(SCENARIOS)
    day = date(2026, 1, 5) + timedelta(days=rng.randrange(0, 540))
    while day.weekday() > 4:
        day += timedelta(days=1)
    # Three at least: with two voices the teacher ends up having people hand tasks to themselves.
    people = rng.sample(PEOPLE, rng.randint(3, 5))
    count = (rng.randint(2, 4) if focus in ("dates", "floues", "anonymes") else 0 if focus == "vide"
             else rng.choice([0, 1, 2, 2, 3, 4]))
    actions = [_draw_action(rng, people, day, focus) for _ in range(count)]
    meeting = rng.choice(meetings)
    absent = rng.choice([p for p in PEOPLE if p not in people])
    count = rng.choice([2, 3]) if focus == "decisions" else 0 if focus == "vide" else rng.choice([0, 1, 1, 2, 2, 3])
    decisions = [{"by": rng.choice(people)} for _ in range(count)]
    if focus == "vide":
        kinds = rng.sample(sorted(TRAPS), rng.choice([1, 2]))
    elif focus and focus.startswith("pieges:"):
        wanted = focus.split(":", 1)[1]
        kinds = [wanted] + rng.sample([kind for kind in sorted(TRAPS) if kind != wanted], 1)
    else:
        kinds = rng.sample(sorted(TRAPS), rng.choice([0, 1, 1, 2]))
    return {
        "domain": domain,
        "meeting": meeting,
        "day": day.isoformat(),
        "people": people,
        "absent": absent,
        "decisions": decisions,
        "actions": actions,
        "traps": [{"kind": kind, "who": rng.choice(people)} for kind in kinds],
        # Talk where nothing is decided: most of a real meeting, and what makes it long.
        "topics": rng.randint(1, 4),
    }


# The meeting is written block by block, one moment each: the teacher strays far less from a short brief than from a
# whole plan, a block that strays is rewritten alone, and the code writes the opening and the end itself.
def slots(spec):
    return ([f"D{n}" for n in range(1, len(spec["decisions"]) + 1)] + [f"A{n}" for n in range(1, len(spec["actions"]) + 1)]
            + [f"P{n}" for n in range(1, len(spec["traps"]) + 1)] + [f"T{n}" for n in range(1, spec["topics"] + 1)])


def brief(spec, slot):
    kind, n = slot[0], int(slot[1:]) - 1
    if kind == "D":
        return (f"{slot}, 6 à 10 répliques : {spec['decisions'][n]['by']} propose la décision {slot}, on en discute, "
                "puis tout le monde l'approuve clairement.")
    if kind == "A":
        action = spec["actions"][n]
        who = action["who"]
        if action["asker"]:
            how = (f"{action['asker']} demande à {who} de s'en charger en disant son prénom "
                   f"(« {who}, tu peux t'en charger ? »), et {who} accepte.")
        else:
            how = f"{who} se propose en disant « je m'en occupe ». Personne ne prononce le prénom de {who} dans ce bloc."
        if action["due"]:
            when = f" L'échéance est dite mot pour mot : « {action['due_said']} »."
        elif action["due_said"]:
            when = f" L'échéance reste floue, dite mot pour mot : « {action['due_said']} »."
        else:
            when = " Personne ne dit quand ce sera fait."
        return f"{slot}, 5 à 8 répliques : on constate que la tâche {slot} est à faire. {how}{when}"
    if kind == "P":
        trap = spec["traps"][n]
        return f"{slot}, 5 à 8 répliques : {TRAPS[trap['kind']].format(who=trap['who'], absent=spec['absent'])}."
    return (f"{slot}, 10 à 16 répliques : une discussion sur le sujet {slot}, avec des constats, des chiffres, des avis, "
            "un désaccord. Rien n'est décidé et personne ne s'engage à rien.")


TEACHER_SYSTEM = ("Tu écris des transcriptions réalistes de réunions en français, pour entraîner un modèle de "
                  "compte rendu. Les personnes, entreprises et chiffres sont fictifs. Tu suis chaque consigne à la lettre.")

HEADER = """Contexte : {domain}, {meeting}. La réunion a lieu le {day}, mais personne ne dit la date du jour.
Participants : {people}.
Style : oral réaliste, avec des hésitations (euh, bon, du coup), des phrases coupées et quelques chiffres."""

RULES = """- En dehors de la décision ou de la tâche de sa consigne, un bloc ne contient aucune décision, aucune tâche acceptée, aucun engagement (« je vais », « je vérifierai », « je m'en occupe », « tu peux regarder ? ») et aucune échéance.
- Un bloc ne récapitule pas les autres, ne conclut pas la réunion et ne dit pas s'il est le premier ou le dernier sujet.
- Un bloc commence par une réplique qui change de sujet naturellement (« Bon, autre point… », « Sinon… »)."""

TEACHER_REQUEST = """Tu écris une réunion fictive, bloc par bloc.

{header}

D'abord la fiche : invente le contenu précis de chaque bloc, adapté au contexte.
- D : une décision, en une phrase.
- A : une tâche, à l'infinitif, sans le responsable ni l'échéance.
- P : ce qui se passe, en une phrase.
- T : un sujet de discussion, en quelques mots.

Ensuite les blocs. Chaque bloc est un moment de la réunion, et il ne s'y passe que ce que sa consigne dit :
{briefs}

Règles pour tous les blocs :
{rules}

Réponds exactement sous cette forme, sans aucun commentaire :
=== FICHE ===
{fiche}
=== {first} ===
Prénom : réplique
Prénom : réplique
=== {second} ===
Prénom : réplique"""

REPAIR_REQUEST = """Tu réécris un seul bloc d'une réunion fictive.

{header}

Fiche de la réunion :
{fiche}

Le bloc à réécrire :
- {brief}

La version précédente est refusée : {why}.

Règles :
{rules}

Réponds seulement avec les répliques du bloc, une par ligne, sous la forme « Prénom : réplique »."""


def _header(spec):
    return HEADER.format(domain=spec["domain"], meeting=spec["meeting"], day=french_day(date.fromisoformat(spec["day"])),
                         people=", ".join(spec["people"]))


def teacher_request(spec):
    wanted = slots(spec)
    return TEACHER_REQUEST.format(
        header=_header(spec), briefs="\n".join(f"- {brief(spec, slot)}" for slot in wanted), rules=RULES,
        fiche="\n".join(f"{slot}: ..." for slot in wanted), first=wanted[0], second=wanted[1] if len(wanted) > 1 else "...")


def repair_request(spec, fiche, slot, why):
    return REPAIR_REQUEST.format(header=_header(spec), fiche="\n".join(f"{s}: {fiche[s]}" for s in slots(spec)),
                                 brief=brief(spec, slot), why=why, rules=RULES)


TURN = re.compile(r"^([^\W\d_][\w'’ -]{0,24}?)\s*:\s*(.+)$")


def read_turns(text):
    turns = []
    for line in text.splitlines():
        turn = TURN.match(line.strip().lstrip("-*• "))
        if turn:
            turns.append((turn.group(1).strip(), turn.group(2).strip()))
        elif line.strip() and turns:
            turns[-1] = (turns[-1][0], turns[-1][1] + " " + line.strip())
    return turns


def read_teacher(reply, spec):
    """(fiche, {slot: turns}) from the teacher's answer; ValueError when it ignored the asked form."""
    parts = re.split(r"^\s*=+\s*(FICHE|[DAPT]\d+)\s*=+\s*$", reply, flags=re.M)
    sections = dict(zip(parts[1::2], parts[2::2]))
    wanted = slots(spec)
    fiche = dict(re.findall(r"^\s*([DAPT]\d+)\s*:\s*(.+?)\s*$", sections.get("FICHE", ""), re.M))
    missing = [slot for slot in wanted if not fiche.get(slot) or slot not in sections]
    if missing:
        raise ValueError(f"réponse du professeur sans {', '.join(missing)}")
    return fiche, {slot: read_turns(sections[slot]) for slot in wanted}


def block_problems(spec, slot, turns):
    """Where a block strays from its brief, as far as the code can tell without reading for meaning."""
    kind, n = slot[0], int(slot[1:]) - 1
    if len(turns) < 3:
        return ["le bloc a moins de trois répliques"]
    problems = []
    speakers = {speaker for speaker, _ in turns}
    unknown = sorted(speakers - set(spec["people"]))
    if unknown:
        problems.append(f"{', '.join(unknown)} ne fait pas partie des participants")
    said = plain(" ".join(text for _, text in turns))
    if kind == "D" and spec["decisions"][n]["by"] not in speakers:
        problems.append(f"{spec['decisions'][n]['by']} ne parle pas dans ce bloc")
    if kind == "A":
        action = spec["actions"][n]
        who, named = action["who"], plain(action["who"]) in said.split()
        if who not in speakers:
            problems.append(f"{who} ne parle pas dans ce bloc")
        if action["asker"] and not named:
            problems.append(f"personne ne prononce le prénom de {who} en lui confiant la tâche")
        if not action["asker"] and named:
            problems.append(f"le prénom de {who} est prononcé, alors que personne ne doit le dire dans ce bloc")
        if action["due_said"] and plain(action["due_said"]) not in said:
            problems.append(f"l'échéance « {action['due_said']} » n'est pas dite mot pour mot")
    return problems


def _item(text):
    """« préparer le devis. » as the app's own samples write an item: « Préparer le devis »."""
    text = text.strip().rstrip(".").strip()
    return text[:1].upper() + text[1:]


# About what the app's segmenter gives: it cuts on a pause once a piece lasts 2.5 s, at 15 s at the latest, whoever
# speaks, and people say 2.7 words a second.
WORDS_PER_SECOND = 2.7
MAX_LINE_WORDS = 38
MIN_LINE_WORDS = 7
PAUSE_ODDS = 0.6
OPENINGS = ["Bon, on commence, on a pas mal de sujets aujourd'hui.", "Allez, on s'y met, merci d'être là.",
            "Bonjour à tous, on démarre si vous voulez bien.", "Bon, tout le monde est là, on y va."]
CLOSINGS = ["Bon, je crois qu'on a fait le tour, merci à tous.", "Très bien, on s'arrête là pour aujourd'hui.",
            "Parfait, merci à tous, bonne journée.", "Bon, on a fini, merci et à la prochaine."]


def timed_lines(turns, rng, lines=None, clock=None):
    """Adds turns to the timed lines the app would hold: [{at, speaker, text}]. Returns (lines, clock).

    A short reply never makes a line of its own: it runs into what follows, as it does in the app.
    """
    lines = [] if lines is None else lines
    clock = rng.uniform(1, 4) if clock is None else clock
    held, speaker = [], None

    def cut():
        nonlocal clock, held
        at = max(int(clock), lines[-1]["at"] + 1) if lines else int(clock)
        text = " ".join(held)
        lines.append({"at": at, "speaker": speaker, "text": text} if speaker else {"at": at, "text": text})
        clock += len(text.split()) / WORDS_PER_SECOND + rng.uniform(0.4, 1.6)
        held = []

    for name, text in turns:
        for sentence in re.split(r"(?<=[.!?…])\s+", text.strip()):
            if not sentence:
                continue
            if held and sum(len(s.split()) for s in held) + len(sentence.split()) > MAX_LINE_WORDS:
                cut()
            if not held:
                speaker = name
            held.append(sentence)
            if sum(len(s.split()) for s in held) >= MIN_LINE_WORDS and rng.random() < PAUSE_ODDS:
                cut()
    if held and lines and sum(len(s.split()) for s in held) < MIN_LINE_WORDS:
        lines[-1]["text"] += " " + " ".join(held)
    elif held:
        cut()
    return lines, clock


def assemble(spec, fiche, written, order, seed, index):
    """The stored example from the blocks in their order, and which lines each block became: {slot: (start, end)}."""
    rng = random.Random(f"minutes-lines-{seed}-{index}")
    lines, clock = timed_lines([(rng.choice(spec["people"]), rng.choice(OPENINGS))], rng)
    spans = {}
    for slot in order:
        start = len(lines)
        lines, clock = timed_lines(written[slot], rng, lines, clock)
        spans[slot] = (start, len(lines))
    lines, _ = timed_lines([(rng.choice(spec["people"]), rng.choice(CLOSINGS))], rng, lines, clock)

    def item(slot, **fields):
        """With the line of the block that says it best: where the app would send someone who wants the proof."""
        start, end = spans[slot]
        text = fiche[slot].strip()
        said = max(lines[start:end] or lines[-1:], key=lambda line: similarity(line["text"], text))
        return {"slot": slot, "text": text, **fields, "at": said["at"]}

    # In the order they were said: minutes follow the meeting.
    decisions = sorted((item(f"D{n}") for n in range(1, len(spec["decisions"]) + 1)), key=lambda d: d["at"])
    actions = sorted((item(f"A{n}", owner=action["owner"], due=action["due"])
                      for n, action in enumerate(spec["actions"], 1)), key=lambda a: a["at"])
    for action in actions:
        action["text"] = _item(action["text"])
    traps = [dict(item(f"P{n}"), kind=trap["kind"]) for n, trap in enumerate(spec["traps"], 1)]
    example = {
        "id": f"minutes-syn-{seed}-{index:05d}",
        "task": NAME,
        "origin": "synthetic",
        "input": {"day": spec["day"], "lines": lines},
        "target": {"summary": "", "decisions": decisions, "actions": actions},
        "truth": {"traps": traps, "dues_said": {f"A{n}": action["due_said"] for n, action in enumerate(spec["actions"], 1)}},
        "meta": {"domain": spec["domain"], "meeting": spec["meeting"], "people": spec["people"],
                 "words": sum(len(line["text"].split()) for line in lines)},
    }
    return example, spans


def disagreements(example, reply, spans):
    """Where a model that reads the meeting without its plan does not find what the plan says.

    {block to blame: what is wrong}: an extra item is traced back to the block that says it.
    """
    result = score(example, reply)
    expected, lines = example["target"], example["input"]["lines"]
    traps = [trap["text"] for trap in example["truth"]["traps"]]
    found = {}
    for text in result["invented"]:
        # An extra item that is one of the planned traps is the reader's mistake, not the meeting's.
        if any(similarity(text, trap) >= TRAP_THRESHOLD for trap in traps):
            continue
        said = max(range(len(lines)), key=lambda i: similarity(lines[i]["text"], text))
        slot = next((slot for slot, (start, end) in spans.items() if start <= said < end), "?")
        found.setdefault(slot, f"un engagement ou une décision en trop : « {text} »")
    for item in expected["decisions"] + expected["actions"]:
        if item["text"] in result["missed"]:
            found.setdefault(item["slot"], f"on ne comprend pas que « {item['text']} » est "
                                           + ("décidé" if item["slot"][0] == "D" else "accepté par quelqu'un"))
    # Dates are not compared: the plan's are computed, a reader's are guessed.
    for n in result["owners"]["wrong"]:
        action = expected["actions"][n]
        found.setdefault(action["slot"], f"on comprend qu'un autre que {action['owner']} s'en charge" if action["owner"]
                         else "on devine qui s'en charge, alors que son prénom ne doit pas être dit")
    return found


TEACHER_TEMPERATURE = 0.7
REPAIR_ROUNDS = 2
BLOCK_TRIES = 2
# A reader is not the student: it may be told what the app's prompt leaves to the model.
READER_NOTE = "\n(Write every line in French.)"
ENGLISH = re.compile(r"\b(the|and|was|were|meeting|discussed)\b", re.I)


def _ask(gateway, model, request):
    return gateway.chat(model, [{"role": "system", "content": TEACHER_SYSTEM}, {"role": "user", "content": request}],
                        temperature=TEACHER_TEMPERATURE)


def _rewrite(gateway, model, spec, fiche, slot, why):
    for _ in range(BLOCK_TRIES):
        turns = read_turns(_ask(gateway, model, repair_request(spec, fiche, slot, why)))
        problems = block_problems(spec, slot, turns)
        if not problems:
            return turns
        why = problems[0]
    raise ValueError(f"le professeur n'a pas su écrire le bloc {slot} ({why})")


def _read(gateway, model, example):
    return gateway.chat(model, [{"role": "system", "content": SYSTEM},
                                {"role": "user", "content": user_prompt(example["input"]) + READER_NOTE}], temperature=0)


def make_example(gateway, teacher, seed, index, corpus=None, focus=None):
    """One meeting written from a plan, then read again without it by two models: sure only when they find the plan."""
    spec = skeleton(seed, index, focus)
    fiche, written = read_teacher(_ask(gateway, teacher["model"], teacher_request(spec)), spec)
    for slot in slots(spec):
        problems = block_problems(spec, slot, written[slot])
        if problems:
            written[slot] = _rewrite(gateway, teacher["model"], spec, fiche, slot, problems[0])
    order = slots(spec)
    random.Random(f"minutes-order-{seed}-{index}").shuffle(order)

    repairs = 0
    for round_ in range(REPAIR_ROUNDS + 1):
        example, spans = assemble(spec, fiche, written, order, seed, index)
        readings = [_read(gateway, model, example) for model in (teacher["verifier"], teacher["model"])]
        first, second = (disagreements(example, reading, spans) for reading in readings)
        # One reader alone often sees a task in a mere wish, or misses a decision: only what both report counts.
        found = {slot: why for slot, why in first.items() if slot in second}
        if not found or round_ == REPAIR_ROUNDS:
            break
        for slot, why in found.items():
            # Talk that slipped into a commitment is simply left out, as long as some talk remains.
            if slot[0] == "T" and sum(s[0] == "T" for s in order) > 1:
                order.remove(slot)
            elif slot != "?":
                written[slot] = _rewrite(gateway, teacher["model"], spec, fiche, slot, why)
            repairs += 1

    # The summary comes from a reading: it saw the meeting as it ended up, the plan only knew its topics.
    example["target"]["summary"] = parse(readings[1], example["input"]["lines"])["summary"]
    problems = list(found.values())
    if not example["target"]["summary"] or ENGLISH.search(example["target"]["summary"]):
        problems.append("le résumé est vide ou n'est pas en français")
    example["status"] = "review" if problems else "ok"
    example["checks"] = {"problems": problems, "repairs": repairs}
    if problems:
        # Whoever reviews the example sees what the two readings found.
        example["checks"]["readings"] = readings
    return example


# --- Meetings that come from elsewhere -------------------------------------------------------

TIMED = re.compile(r"^\[?(?:(\d+):)?(\d{1,2}):(\d{2})\]?\s+(.+)$")


def read_input(text, day=None):
    """A pasted or imported transcript -> the app's timed lines. Accepts « [02:03] … », « Prénom : … » or plain text."""
    turns, lines = [], []
    for raw in text.splitlines():
        raw = raw.strip()
        if not raw:
            continue
        timed = TIMED.match(raw)
        if timed:
            hours, minutes, seconds, words = timed.groups()
            lines.append({"at": int(hours or 0) * 3600 + int(minutes) * 60 + int(seconds), "text": words})
            continue
        turn = TURN.match(raw)
        turns.append((turn.group(1).strip(), turn.group(2).strip()) if turn else (None, raw))
    if not lines:
        lines, _ = timed_lines(turns, random.Random(text))
    if not lines:
        raise ValueError("aucune ligne de transcription")
    return {"day": day or date.today().isoformat(), "lines": lines}


def read_target(text, given):
    """A reference typed or corrected by hand, in the app's own format: each item names the time of its line."""
    problems = format_problems(text, given["lines"])
    if problems:
        raise ValueError(" ; ".join(problems))
    return parse(text, given["lines"])
