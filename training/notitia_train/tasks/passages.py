"""The passages the app's core gives a model for a question, cut from the made-up meetings (core/src/search)."""

import math
from collections import Counter

from .text import stems

# Of the core: how long a passage is (passages.rs) and how many a model is given (answer.rs). tests/test_passages.py
# fails when the core changes them.
WORDS, MOST_SOURCES = 80, 4


def cut(meeting, named=False):
    """Lines said in a row up to about WORDS words, never cutting one nor mixing two speakers. Unless `named`, nobody
    knows who speaks, as on the phone until the voices are told apart (E2): the passages then run across speakers."""
    found, words = [], 0
    for line in meeting["input"]["lines"]:
        text = (line.get("text") or "").strip()
        if not text:
            continue
        name, count = line.get("speaker") if named else None, len(text.split())
        if found and found[-1]["name"] == name and words + count <= WORDS:
            found[-1]["text"] += f" {text}"
            found[-1]["ats"].append(line["at"])
            words += count
        else:
            found.append({"meeting": meeting["id"], "day": meeting["input"]["day"], "name": name, "text": text,
                          "ats": [line["at"]]})
            words = count
    return found


class Shelf:
    """Every passage of a set of meetings, and the closest to a question. Stands in for the vectors of the core: it
    counts the words in common, the rare ones most."""

    def __init__(self, meetings):
        meetings = list(meetings)
        self.meetings = {meeting["id"]: meeting for meeting in meetings}
        self._cut = {named: [(p, stems(p["text"])) for m in meetings for p in cut(m, named)] for named in (False, True)}
        held = Counter(word for _, words in self._cut[False] for word in words)
        self._weight = {word: math.log(1 + len(self._cut[False]) / count) for word, count in held.items()}

    def holding(self, meeting_id, at, named=False):
        """The passage a line ended up in."""
        return next(p for p, _ in self._cut[named] if p["meeting"] == meeting_id and at in p["ats"])

    def around(self, passage, named=False):
        """A passage with the one before and the one after it in its meeting."""
        mine = [p for p, _ in self._cut[named] if p["meeting"] == passage["meeting"]]
        n = mine.index(passage)
        return mine[max(0, n - 1):n + 2]

    def any(self, rng, named=False):
        """A few passages drawn at random."""
        return [p for p, _ in rng.sample(self._cut[named], min(20, len(self._cut[named])))]

    def closest(self, question, named=False):
        """The passages that share a word with the question, the closest first."""
        asked = stems(question)
        scored = [(sum(self._weight.get(word, 0) for word in asked & words), n)
                  for n, (_, words) in enumerate(self._cut[named])]
        return [self._cut[named][n][0] for score, n in sorted(scored, key=lambda s: (-s[0], s[1])) if score]
