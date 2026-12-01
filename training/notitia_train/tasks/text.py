"""Comparing what a model wrote with what was expected, without asking another model."""

import re
import unicodedata

STOPWORDS = frozenset("""
    a ai au aux avec avoir ce ces cet cette d dans de des du elle en est et etre faire fait faut il ils j je l la le les
    leur leurs lui m ma mais me mes mon n ne nos notre nous on ont ou par pas pour qu que qui s sa se sera ses son sont
    sur t ta te tes ton tu un une va vos votre vous y
""".split())


def plain(text):
    """Lowercase, without accents or punctuation: « L’équipe » and « l'equipe » compare equal."""
    text = unicodedata.normalize("NFKD", text.lower())
    text = "".join(c for c in text if not unicodedata.combining(c))
    return re.sub(r"[^a-z0-9]+", " ", text).strip()


def stems(text):
    """The words that carry the meaning, cut short so « envoyer », « envoie » and « envoyé » meet."""
    found = set()
    for word in plain(text).split():
        if word in STOPWORDS or (len(word) < 3 and not word.isdigit()):
            continue
        if len(word) > 3 and word[-1] in "sx":
            word = word[:-1]
        found.add(word[:5].replace("y", "i"))
    return found


def similarity(a, b):
    """0 when two texts share no meaningful word, 1 when they share all of them."""
    a, b = stems(a), stems(b)
    return 2 * len(a & b) / (len(a) + len(b)) if a and b else 0.0


def align(found, expected, score, threshold):
    """Pairs each found item with at most one expected item, best matches first: [(found index, expected index)]."""
    candidates = sorted(
        ((score(f, e), i, j) for i, f in enumerate(found) for j, e in enumerate(expected)),
        key=lambda c: -c[0],
    )
    pairs, used_found, used_expected = [], set(), set()
    for value, i, j in candidates:
        if value < threshold:
            break
        if i not in used_found and j not in used_expected:
            pairs.append((i, j))
            used_found.add(i)
            used_expected.add(j)
    return sorted(pairs)


def f1(matched, found, expected):
    """1 when there was nothing to find and nothing was found."""
    if not found and not expected:
        return 1.0
    return 2 * matched / (found + expected)


def unsourced_names(written, source):
    """Capitalised words of the answer that the source never says: a name the model made up."""
    known = set(plain(source).split())
    made_up = []
    for sentence in re.split(r"[.!?:|\n]+", written):
        words = re.findall(r"[^\W\d_]+(?:-[^\W\d_]+)*", sentence)
        # The first word of a sentence is capitalised whatever it is.
        for word in words[1:]:
            if word[0].isupper() and len(word) > 2 and not set(plain(word).split()) <= known and word not in made_up:
                made_up.append(word)
    return made_up


def sentences(text):
    return [s for s in re.split(r"(?<=[.!?…])\s+", text.strip()) if s]
