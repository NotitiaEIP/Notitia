"""Behaviour tests: named things a reply must do, each counted over every case where it can be seen.

A task module lists its tests in CHECKS. Each test turns one marked example into cases, (passed, reason) pairs; an
example where the test cannot be seen (no anonymous volunteer, no trap of that kind) gives it no case at all.
"""

from dataclasses import dataclass
from typing import Callable

FEW_CASES = 5
# Raised whenever a test changes: marks taken before then must be taken again.
CHECKS_VERSION = 1


@dataclass(frozen=True)
class Check:
    id: str
    label: str
    critical: bool
    cases: Callable[[dict, dict], list]


def run(task, example, score):
    """{check id: [[passed, reason], …]} for one example, leaving out the tests it gives no case to."""
    found = {}
    for check in task.CHECKS:
        cases = [[bool(ok), "" if ok else reason] for ok, reason in check.cases(example, score)]
        if cases:
            found[check.id] = cases
    return found


def tally(task, marked):
    """One row per test of the task, in its order, over marked examples (each with its id and checks)."""
    rows = []
    for check in task.CHECKS:
        cases, failures = [], []
        for item in marked:
            for ok, reason in (item.get("checks") or {}).get(check.id, []):
                cases.append(ok)
                if not ok:
                    failures.append({"example": item["id"], "reason": reason})
        rows.append({"id": check.id, "label": check.label, "critical": check.critical, "passed": sum(cases),
                     "cases": len(cases), "few": len(cases) < FEW_CASES, "failures": failures})
    return rows


def failure_rate(row):
    return (row["cases"] - row["passed"]) / row["cases"] if row["cases"] else None


def category_totals(task, marked):
    """Errors of each kind over marked examples, most frequent first, with the data that would train them away."""
    counts = {}
    for item in marked:
        for name, count in (item.get("categories") or {}).items():
            counts[name] = counts.get(name, 0) + count
    order = list(task.CATEGORIES)
    ranked = sorted((name for name, count in counts.items() if count),
                    key=lambda name: (-counts[name], order.index(name) if name in order else len(order)))
    focus = getattr(task, "CATEGORY_FOCUS", {})
    return [{"id": name, "label": task.CATEGORIES.get(name, name), "count": counts[name], "focus": focus.get(name)}
            for name in ranked]
