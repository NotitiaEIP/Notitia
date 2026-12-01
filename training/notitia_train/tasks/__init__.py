"""One module per job the app gives a model: its exact prompt, its parser, its made-up data and its marks.

A task module holds NAME, TITLE, ROLE, SYSTEM, METRICS, MAX_NEW_TOKENS, APP_FILE and APP_TEMPLATE, and the functions
user_prompt(input), target_text(target), problems(input, reply), score(example, reply), summarize(scores),
make_example(...), read_input(text, day) and read_target(text, input).

It also says how its replies are judged, so the workshop never needs to know the task: CHECKS (behaviour tests,
see checks.py), CATEGORIES with categories(example, score) (errors by kind), and CATEGORY_FOCUS (the made-up data
that trains a kind of error away).
"""

from . import answer, minutes

TASKS = {task.NAME: task for task in (minutes, answer)}

# The other jobs of the app, shown in the workshop so the road ahead stays visible.
PLANNED = [
    {"name": "embed", "title": "Recherche",
     "role": "Retrouve les passages qui répondent à une question.",
     "next": "Distiller Qwen3-Embedding 8B (passerelle) dans un petit modèle de vecteurs."},
    {"name": "transcribe", "title": "Transcription",
     "role": "Écrit ce qui est dit, en français de réunion.",
     "next": "Banc de mesure sur le jeu d'évaluation (T-91), puis adaptation de Whisper ou Parakeet."},
    {"name": "agenda", "title": "Ordre du jour",
     "role": "Coche les points abordés pendant la réunion.",
     "next": "À entraîner sur la même base que le compte rendu, quand US-35 fixera son format."},
]


def get(name):
    if name not in TASKS:
        raise SystemExit(f"Fonction inconnue : {name}. Au choix : {', '.join(TASKS)}.")
    return TASKS[name]


def messages(task, example):
    return [{"role": "system", "content": task.SYSTEM},
            {"role": "user", "content": task.user_prompt(example["input"])}]
