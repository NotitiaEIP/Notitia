"""Turns a trained module into the one GGUF file the core runs with llama.cpp (T-105)."""

import subprocess
import sys

from .config import ROOT
from .local import cached_first
from .tasks.appsource import APP_ROOT

# The llama.cpp the core builds, on the ggml of its whisper.cpp: a file written by another converter may hold what the
# core's library cannot read. tests/test_gguf.py fails once the two drift apart.
LLAMA_CPP = "a956a852c9c8bc1fb07206364838ddef299178c0"
REPOSITORY = "https://github.com/ggml-org/llama.cpp"
# The converter and the Python it imports, a few megabytes: never the C++, which the core builds.
FILES = ("/convert_hf_to_gguf.py", "/conversion/", "/gguf-py/", "/LICENSE")
TOOLS = ROOT / ".tools" / "llama.cpp"
# 8 bits: the module keeps its marks, and Python alone writes it. 4 bits needs llama-quantize, a program of llama.cpp.
TYPE = "q8_0"


def core_pin():
    """The commit of llama.cpp the core builds, None while it builds none."""
    listed = subprocess.run(["git", "ls-files", "--stage", "--", "core/ggml/llama.cpp"], cwd=APP_ROOT,
                            capture_output=True, text=True).stdout.split()
    return listed[1] if len(listed) > 1 and listed[0] == "160000" else None


def git(*args):
    done = subprocess.run(["git", *args], cwd=TOOLS, capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"Impossible de récupérer le convertisseur de llama.cpp (git {args[0]}) : {done.stderr.strip()}")
    return done.stdout.strip()


def converter():
    """llama.cpp's converter at LLAMA_CPP, fetched the first time without its history."""
    if not (TOOLS / ".git").exists():
        TOOLS.mkdir(parents=True, exist_ok=True)
        git("init", "--quiet")
        git("remote", "add", "origin", REPOSITORY)
    if subprocess.run(["git", "rev-parse", "HEAD"], cwd=TOOLS, capture_output=True, text=True).stdout.strip() != LLAMA_CPP:
        print(f"Récupération du convertisseur de llama.cpp ({LLAMA_CPP[:8]})…", flush=True)
        git("sparse-checkout", "set", "--no-cone", *FILES)
        git("fetch", "--quiet", "--depth", "1", "--filter=blob:none", "origin", LLAMA_CPP)
        git("checkout", "--quiet", "--detach", "FETCH_HEAD")
    return TOOLS / "convert_hf_to_gguf.py"


def merge(base, adapter, folder, token=None):
    """The module folded into its base, in bfloat16 on the processor: on a graphics card the workshop holds the base
    in 4 bits, and the merged weights would keep that rounding."""
    import torch
    from peft import PeftModel
    from transformers import AutoModelForCausalLM, AutoTokenizer

    model = cached_first(AutoModelForCausalLM.from_pretrained, base, dtype=torch.bfloat16)
    model = PeftModel.from_pretrained(model, adapter, token=token).merge_and_unload()
    model.save_pretrained(str(folder))
    cached_first(AutoTokenizer.from_pretrained, base).save_pretrained(str(folder))


def convert(merged, out):
    """The GGUF of a merged model, written by the converter in this Python, which already has torch and transformers."""
    done = subprocess.run([sys.executable, str(converter()), str(merged), "--outfile", str(out), "--outtype", TYPE])
    if done.returncode:
        raise SystemExit("La conversion en GGUF a échoué : voir les messages au-dessus.")
