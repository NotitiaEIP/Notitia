"""Long commands started from the workshop: one folder per job, with its log and how far it got."""

import json
import os
import queue
import subprocess
import sys
import threading
import time
from pathlib import Path

from .config import ROOT

JOBS = ROOT / "outputs" / "jobs"
JOB_DIR_VARIABLE = "NOTITIA_JOB_DIR"
# What still moves. A job the workshop no longer follows is 'left' until its process ends, then 'ended'; a job
# 'waiting' starts when the step before it ends well.
ACTIVE = ("waiting", "queued", "running", "left")
BROKEN_CHAIN = "l'étape précédente n'a pas abouti"
OOM_HINT = ("La carte graphique manque de mémoire : baissez max_length dans la recette (2048), "
            "ou fermez les autres programmes.")
LOG_TAIL_BYTES = 200_000
LOG_TAIL_LINES = 300


def report(done, total, **details):
    """Tells the workshop how far the running command got; does nothing when the command runs in a terminal."""
    folder = os.environ.get(JOB_DIR_VARIABLE)
    if not folder:
        return
    _write(Path(folder) / "progress.json", {"done": done, "total": total, **details})


def history(**point):
    """Adds a point to the curve the workshop draws (training loss, memory); does nothing in a terminal."""
    folder = os.environ.get(JOB_DIR_VARIABLE)
    if not folder:
        return
    with open(Path(folder) / "history.jsonl", "a", encoding="utf-8") as f:
        f.write(json.dumps({"at": round(time.time(), 1), **point}, ensure_ascii=False) + "\n")


def _history(folder):
    try:
        with open(folder / "history.jsonl", encoding="utf-8") as f:
            return [json.loads(line) for line in f if line.strip()]
    except (OSError, ValueError):
        return []


def result(data):
    """Leaves what the command found for the workshop to show; does nothing in a terminal."""
    folder = os.environ.get(JOB_DIR_VARIABLE)
    if folder:
        _write(Path(folder) / "result.json", data)


def _write(path, data):
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
    os.replace(temporary, path)


def _read(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def alive(pid):
    if not pid:
        return False
    if sys.platform == "win32":
        import ctypes
        # os.kill(pid, 0) would end the process on Windows.
        handle = ctypes.windll.kernel32.OpenProcess(0x1000, False, pid)
        if not handle:
            return False
        code = ctypes.c_ulong()
        ctypes.windll.kernel32.GetExitCodeProcess(handle, ctypes.byref(code))
        ctypes.windll.kernel32.CloseHandle(handle)
        return code.value == 259
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    return True


def stop(pid):
    if sys.platform == "win32":
        # The command starts children of its own (data workers): end the whole tree.
        subprocess.run(["taskkill", "/PID", str(pid), "/T", "/F"], capture_output=True)
    else:
        os.kill(pid, 15)


def log_tail(folder):
    """The end of a job's log as a terminal would show it: a progress bar that redraws itself keeps one line."""
    try:
        with open(folder / "log.txt", "rb") as f:
            f.seek(0, os.SEEK_END)
            f.seek(max(0, f.tell() - LOG_TAIL_BYTES))
            text = f.read().decode("utf-8", errors="replace")
    except OSError:
        return ""
    lines = [line.rstrip().rsplit("\r", 1)[-1] for line in text.split("\n")]
    return "\n".join([line for line in lines if line.strip()][-LOG_TAIL_LINES:])


class Runner:
    """Starts the queued commands: one at a time in each lane, so two trainings never fight for the GPU."""

    LANES = ("heavy", "light", "serve")

    def __init__(self):
        self._queues = {lane: queue.Queue() for lane in self.LANES}
        self._running = {}
        # The jobs that wait for another one: {job it waits for: [its ids]}.
        self._waiting = {}
        self._lock = threading.Lock()
        JOBS.mkdir(parents=True, exist_ok=True)
        for job in self.jobs():
            # Jobs of a workshop that was closed: their process may still be at work.
            if job["status"] in ("queued", "waiting") or (job["status"] in ("running", "left") and not alive(job.get("pid"))):
                self._save(dict(job, status="interrupted" if job["status"] != "left" else "ended", ended=_now()))
            elif job["status"] == "running":
                self._save(dict(job, status="left"))
        for lane in self.LANES:
            threading.Thread(target=self._work, args=(lane,), daemon=True).start()
        threading.Thread(target=self._watch_left, daemon=True).start()

    def _save(self, job):
        _write(JOBS / job["id"] / "job.json", job)
        return job

    def submit(self, title, argv, lane="heavy", files=None, after=None):
        """Queues `run <argv>`. `files` are written in the job's folder first: {name: text}. With `after`, the job
        waits for that one, and starts only if it ends well."""
        with self._lock:
            stamp = time.strftime("%Y%m%d-%H%M%S")
            number = sum(1 for path in JOBS.glob(f"{stamp}*"))
            job_id = f"{stamp}-{argv[0]}" + (f"-{number}" if number else "")
            folder = JOBS / job_id
            folder.mkdir(parents=True)
        for name, text in (files or {}).items():
            (folder / name).write_text(text, encoding="utf-8")
        argv = [str(folder / arg[1:]) if arg.startswith("@") else arg for arg in argv]
        job = {"id": job_id, "title": title, "argv": argv, "lane": lane, "status": "queued", "created": _now(),
               "command": "run " + " ".join(shown(arg) for arg in argv), "after": after}
        with self._lock:
            before = _read(JOBS / after / "job.json") if after else None
            if before and before["status"] in ACTIVE:
                self._waiting.setdefault(after, []).append(job_id)
                return self._save(dict(job, status="waiting"))
        if after and (not before or before["status"] != "done"):
            return self._save(dict(job, status="cancelled", reason=BROKEN_CHAIN, ended=_now()))
        self._save(job)
        self._queues[lane].put(job_id)
        return job

    def _release(self, job_id, succeeded):
        """Starts what waited for a job that ended well; cancels it, and all that follows, otherwise."""
        with self._lock:
            followers = self._waiting.pop(job_id, [])
        for follower in followers:
            job = _read(JOBS / follower / "job.json")
            if not job or job["status"] != "waiting":
                continue
            if succeeded:
                self._save(dict(job, status="queued"))
                self._queues[job["lane"]].put(follower)
            else:
                self._save(dict(job, status="cancelled", reason=BROKEN_CHAIN, ended=_now()))
                self._release(follower, False)

    def _work(self, lane):
        while True:
            job_id = self._queues[lane].get()
            job = _read(JOBS / job_id / "job.json")
            if not job or job["status"] != "queued":
                continue
            folder = JOBS / job_id
            environment = dict(os.environ, **{JOB_DIR_VARIABLE: str(folder), "PYTHONUNBUFFERED": "1"})
            with open(folder / "log.txt", "wb") as log:
                process = subprocess.Popen([sys.executable, "-X", "utf8", "-m", "notitia_train", *job["argv"]],
                                           cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, env=environment)
                self._running[job_id] = process
                self._save(dict(job, status="running", started=_now(), pid=process.pid))
                code = process.wait()
            self._running.pop(job_id, None)
            job = _read(folder / "job.json")
            if job["status"] != "cancelled":
                job = self._save(dict(job, status="done" if code == 0 else "failed", code=code, ended=_now()))
            self._release(job_id, job["status"] == "done")

    def _watch_left(self):
        while True:
            time.sleep(5)
            for job in self.jobs():
                if job["status"] == "left" and not alive(job.get("pid")):
                    self._save(dict(job, status="ended", ended=_now()))

    def cancel(self, job_id):
        job = _read(JOBS / job_id / "job.json")
        if not job or job["status"] not in ACTIVE:
            return job
        waited = job["status"] == "waiting"
        job = self._save(dict(job, status="cancelled", ended=_now()))
        if job.get("pid") and alive(job["pid"]):
            stop(job["pid"])
        # A running job hands on when its process ends; one that never started hands on now.
        if waited:
            self._release(job_id, False)
        return job

    def jobs(self):
        found = [_read(path) for path in sorted(JOBS.glob("*/job.json"), reverse=True)]
        return [dict(job, progress=_read(JOBS / job["id"] / "progress.json")) for job in found if job]

    def job(self, job_id):
        folder = JOBS / job_id
        job = _read(folder / "job.json")
        if not job:
            return None
        log = log_tail(folder)
        return dict(job, progress=_read(folder / "progress.json"), result=_read(folder / "result.json"), log=log,
                    history=_history(folder), hint=OOM_HINT if "CUDA out of memory" in log else None)


def shown(arg):
    """An argument as one would type it in a terminal."""
    try:
        arg = Path(arg).relative_to(ROOT).as_posix() if Path(arg).is_absolute() else arg
    except ValueError:
        pass
    return f'"{arg}"' if " " in arg else arg


def _now():
    return time.strftime("%Y-%m-%d %H:%M:%S")
