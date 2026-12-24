"""Reads a prompt straight from the app's source, Kotlin or Rust, to tell when the app and the training drift apart."""

import re
import textwrap

from ..config import ROOT

# The workshop lives in the app's repo, in training/: the app is the folder above.
APP_ROOT = ROOT.parent

RUST_ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\", '"': '"', "'": "'", "0": "\0"}


def kotlin_template(source, name):
    """The value of `val name = \"\"\"...\"\"\".trimIndent()` with its $CONSTANTS filled in; None without it."""
    constants = dict(re.findall(r'const val (\w+) = "([^"]*)"', source))
    constants.update(re.findall(r"const val (\w+) = (\d+)\b", source))
    match = re.search(rf'val {name} = """(.*?)"""\.trimIndent\(\)', source, re.S)
    if not match:
        return None
    body = textwrap.dedent(match.group(1)).strip("\n")
    return re.sub(r"\$\{?(\w+)\}?", lambda m: constants.get(m.group(1), m.group(0)), body)


def rust_literal(source, start):
    """The text of the Rust string literal that opens at `start`, escapes and line continuations read."""
    text, at = [], start + 1
    while source[at] != '"':
        if source[at] != "\\":
            text.append(source[at])
            at += 1
            continue
        escaped = source[at + 1]
        if escaped == "\n":
            # A backslash at the end of a line joins it to the next, without its indent.
            at += 2
            while source[at] in " \t\n":
                at += 1
            continue
        text.append(RUST_ESCAPES.get(escaped, escaped))
        at += 2
    return "".join(text)


def rust_template(source, constants, name, fills):
    """The text `fn name` gives to `format!`, its {CONSTANTS} and its {fills} put in; None without it."""
    function = re.search(rf"\bfn {name}\(", source)
    opening = function and re.compile(r'format!\(\s*"').search(source, function.end())
    if not opening:
        return None
    values = {**constants, **fills}
    template = rust_literal(source, opening.end() - 1)
    return re.sub(r"\{\{|\}\}|\{(\w+)\}",
                  lambda m: m.group(0)[0] if not m.group(1) else values.get(m.group(1), m.group(0)), template)


def rust_constant(source, name):
    """The text of `const name: &str = "..."`, escapes read; None without it."""
    found = re.search(rf'\bconst {name}: &str = "', source)
    return rust_literal(source, found.end() - 1) if found else None


def rust_constants(path):
    """The string and number constants of a Rust file and of the module that holds it (minutes/prompt.rs: minutes.rs)."""
    constants = {}
    for file in (path.parent.with_suffix(".rs"), path):
        if file.exists():
            source = file.read_text(encoding="utf-8")
            constants.update(re.findall(r'const (\w+): &str = "([^"]*)";', source))
            constants.update(re.findall(r"const (\w+): \w+ = (\d+);", source))
    return constants


def app_template(task):
    """The prompt the app sends for this task, read from its source; None when the file or the prompt is gone."""
    path = APP_ROOT / task.APP_FILE
    if not path.exists():
        return None
    source = path.read_text(encoding="utf-8")
    if path.suffix == ".rs":
        # A prompt a function writes (minutes/prompt.rs), or one the core holds whole (search/answer.rs).
        written = rust_template(source, rust_constants(path), task.APP_TEMPLATE, getattr(task, "APP_FILLS", {}))
        return written if written is not None else rust_constant(source, task.APP_TEMPLATE)
    return kotlin_template(source, task.APP_TEMPLATE)


def contract_state(task):
    """'same', 'changed' or 'unknown' (the workshop was copied out of the app's repo)."""
    if not (APP_ROOT / task.APP_FILE.split("/")[0]).is_dir():
        return "unknown"
    # A prompt that moved is a change too: the task must follow it, or it trains on what the app no longer sends.
    return "same" if app_template(task) == task.SYSTEM else "changed"
