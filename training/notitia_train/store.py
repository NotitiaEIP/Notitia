"""The examples of every task: where they come from, which are sure, which are kept aside for testing."""

import hashlib
import json
import os
import time
from contextlib import contextmanager
from datetime import date
from pathlib import Path

from .config import ROOT

DATA = ROOT / "data"
# Real meetings recorded with consent: personal data, kept out of Git (see .gitignore).
PRIVATE = DATA / "private"

ORIGINS = {
    "synthetic": "inventé par le modèle professeur",
    "team": "écrit ou corrigé par l'équipe",
    "public": "corpus public",
    "consented": "vraie réunion, avec l'accord écrit des participants",
}
# ok: sure enough to train on. review: someone must look. unlabeled: no reference yet. rejected: kept out for good.
STATUSES = ["ok", "review", "unlabeled", "rejected"]
# A few hand-written examples per task, for tests and « run train --smoke »: never part of the real data.
SAMPLE_SET = "sample"
# Hand-written cases the generator cannot make: never trained on, always in the test.
CASES_SET = "cases"


def _folders(task):
    return [DATA / task, PRIVATE / task]


def _read(path):
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


def _write(path, records):
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix(".tmp")
    with open(temporary, "w", encoding="utf-8", newline="\n") as f:
        for record in records:
            f.write(json.dumps({k: v for k, v in record.items() if k != "set"}, ensure_ascii=False) + "\n")
    os.replace(temporary, path)


@contextmanager
def _locked(task):
    """One writer at a time: the workshop and a generation running beside it share the same files."""
    lock = DATA / task / ".lock"
    lock.parent.mkdir(parents=True, exist_ok=True)
    deadline = time.monotonic() + 30
    while True:
        try:
            os.close(os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
            break
        except FileExistsError:
            # A writer that crashed leaves its lock behind.
            if time.monotonic() > deadline or time.time() - lock.stat().st_mtime > 60:
                lock.unlink(missing_ok=True)
            time.sleep(0.05)
    try:
        yield
    finally:
        lock.unlink(missing_ok=True)


def examples(task, statuses=("ok",), sample=False):
    """The examples of a task; `sample` gives the hand-written ones instead of the real data."""
    found = []
    for folder in _folders(task):
        for path in sorted(folder.glob("*.jsonl")):
            if (path.stem == SAMPLE_SET) != sample or path.stem == CASES_SET:
                continue
            for record in _read(path):
                if statuses is None or record.get("status", "ok") in statuses:
                    record["set"] = path.stem
                    found.append(record)
    return found


def cases(task):
    """The hand-written cases of a task, marked beside its test examples."""
    path = DATA / task / f"{CASES_SET}.jsonl"
    found = [r for r in _read(path) if r.get("status", "ok") == "ok"] if path.exists() else []
    for record in found:
        record["set"] = CASES_SET
    return found


def _everything(task):
    return examples(task, statuses=None) + examples(task, statuses=None, sample=True) + cases(task)


def get(task, example_id):
    return next((e for e in _everything(task) if e["id"] == example_id), None)


def check(record):
    """Why a record must not enter the data; [] when it may."""
    problems = [f"champ manquant : {field}" for field in ("id", "task", "origin", "input") if not record.get(field)]
    if record.get("origin") not in ORIGINS:
        problems.append(f"origine inconnue : {record.get('origin')} (au choix : {', '.join(ORIGINS)})")
    if record.get("origin") == "public" and not record.get("license"):
        problems.append("un corpus public doit indiquer sa licence")
    if record.get("origin") == "consented" and not record.get("consent"):
        problems.append("une vraie réunion doit indiquer la référence de l'accord écrit des participants")
    if record.get("status", "ok") not in STATUSES:
        problems.append(f"statut inconnu : {record.get('status')}")
    if record.get("status", "ok") in ("ok", "review") and not record.get("target"):
        problems.append("un exemple sans référence doit avoir le statut « unlabeled »")
    return problems


def add(task, set_name, records):
    """Appends new examples to a set; the ones whose id is already there are skipped. Returns how many went in."""
    for record in records:
        problems = check(record)
        if problems:
            raise ValueError(f"{record.get('id', 'exemple sans id')} : {' ; '.join(problems)}")
    with _locked(task):
        known = {e["id"] for e in _everything(task)}
        added = 0
        for private in (False, True):
            batch = [r for r in records if (r["origin"] == "consented") == private and r["id"] not in known]
            if not batch:
                continue
            path = (PRIVATE if private else DATA) / task / f"{set_name}.jsonl"
            path.parent.mkdir(parents=True, exist_ok=True)
            with open(path, "a", encoding="utf-8", newline="\n") as f:
                for record in batch:
                    record.setdefault("status", "ok")
                    record.setdefault("created", date.today().isoformat())
                    f.write(json.dumps({k: v for k, v in record.items() if k != "set"}, ensure_ascii=False) + "\n")
                    known.add(record["id"])
                    added += 1
        return added


def update(task, example_id, **changes):
    """Changes fields of one example in place; returns the new record, or None when the id is unknown."""
    with _locked(task):
        for folder in _folders(task):
            for path in sorted(folder.glob("*.jsonl")):
                records = _read(path)
                for record in records:
                    if record["id"] == example_id:
                        record.update(changes)
                        problems = check(record)
                        if problems:
                            raise ValueError(" ; ".join(problems))
                        _write(path, records)
                        return record
    return None


def is_test(key, test_ratio):
    # Hash of the id, not random: every machine of the team gets exactly the same split.
    bucket = int(hashlib.sha1(key.encode("utf-8")).hexdigest()[:8], 16) % 1000
    return bucket < test_ratio * 1000


def side(example, test_ratio):
    """'train' or 'test'. An example made from a meeting follows it, so no test meeting leaks into training."""
    if example.get("split") in ("train", "test"):
        return example["split"]
    if example.get("set") == CASES_SET:
        return "test"
    key = (example.get("meta") or {}).get("meeting") or example["id"]
    return "test" if is_test(key, test_ratio) else "train"


def split(found, test_ratio):
    train = [e for e in found if side(e, test_ratio) == "train"]
    test = [e for e in found if side(e, test_ratio) == "test"]
    # Tiny sample files would otherwise leave one side empty.
    if not train:
        train, test = test[1:], test[:1]
    if not test:
        test = train[-1:]
    return train, test


def shareable(found):
    """What may leave this computer for a big model: never a real meeting, whose words stay here."""
    return [e for e in found if e.get("origin") != "consented"]


def test_set(task, test_ratio):
    """Every example a model is marked on: the test side of the sure data, and the hand-written cases."""
    sure = examples(task)
    return (split(sure, test_ratio)[1] if sure else []) + cases(task)


def fingerprint(found):
    """A short name for exactly this set of examples: two marks compare only when they share it."""
    digest = hashlib.sha256()
    for example in sorted(found, key=lambda e: e["id"]):
        content = json.dumps([example["id"], example["input"], example.get("target")], ensure_ascii=False, sort_keys=True)
        digest.update(content.encode("utf-8"))
    return digest.hexdigest()[:10]


def counts(task, test_ratio):
    """What the workshop shows about a task's data at a glance."""
    found = examples(task, statuses=None)
    sure = [e for e in found if e.get("status", "ok") == "ok"]
    train, test = split(sure, test_ratio) if sure else ([], [])
    by_status = {status: sum(e.get("status", "ok") == status for e in found) for status in STATUSES}
    by_origin = {origin: sum(e["origin"] == origin for e in sure) for origin in ORIGINS}
    return {"total": len(found), "train": len(train), "test": len(test), "status": by_status,
            "origin": {origin: count for origin, count in by_origin.items() if count},
            "fingerprint": fingerprint(test + cases(task)) if test else None}


def relative(path):
    return Path(path).resolve().relative_to(ROOT).as_posix()
