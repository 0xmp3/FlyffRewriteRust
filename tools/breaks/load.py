"""How busy the machine is, and the queue that starts test runs by it (issue #130).

The PC is shared: several agents build and test at once, or the game runs. A fixed number of parallel runs is
too many then and too few on a quiet machine. `BREAKS_JOBS=auto` (the default) starts one more run only while
the CPU and the memory have room for it, and always keeps MIN_JOBS going so that a run finishes on a full machine too.
"""
import ctypes, os, subprocess, time

MIN_JOBS = 2
MAX_JOBS = max(MIN_JOBS, (os.cpu_count() or 4) - 2)
CPU_ROOM = 85  # percent busy: above it no further run starts
MEM_ROOM_GB = 6  # free memory: below it no further run starts
STAGGER_S = 1.0  # a new run needs a moment to show up in the CPU figure


def cpu_times():
    """(idle, total) since boot in any unit, or None where this system does not say."""
    if os.name == "nt":
        idle, kernel, user = ctypes.c_uint64(), ctypes.c_uint64(), ctypes.c_uint64()
        if not ctypes.windll.kernel32.GetSystemTimes(ctypes.byref(idle), ctypes.byref(kernel), ctypes.byref(user)):
            return None
        return idle.value, kernel.value + user.value  # Windows counts idle time as kernel time
    try:
        with open("/proc/stat", encoding="ascii") as f:
            v = [int(x) for x in f.readline().split()[1:9]]
        return v[3] + v[4], sum(v)
    except (OSError, ValueError, IndexError):
        return None


def free_mem_gb():
    if os.name == "nt":
        class Status(ctypes.Structure):
            _fields_ = [("length", ctypes.c_ulong), ("load", ctypes.c_ulong)] + [
                (n, ctypes.c_uint64) for n in ("total", "avail", "tpage", "apage", "tvirt", "avirt", "aext")]
        s = Status()
        s.length = ctypes.sizeof(s)
        return s.avail / 2**30 if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(s)) else None
    try:
        with open("/proc/meminfo", encoding="ascii") as f:
            return next(int(l.split()[1]) for l in f if l.startswith("MemAvailable:")) / 2**20
    except (OSError, ValueError, StopIteration):
        return None


class Gate:
    """May one more run start now? `jobs`: a fixed number, or None for by load."""

    def __init__(self, jobs=None):
        self.jobs = jobs
        self.last = cpu_times()
        self.last_start = 0.0
        self.busy = 100.0

    def sample(self):
        """The CPU use since the last sample."""
        now = cpu_times()
        if now and self.last and now[1] > self.last[1]:
            self.busy = 100.0 * (1 - (now[0] - self.last[0]) / (now[1] - self.last[1]))
        self.last = now

    def open(self, running):
        if self.jobs:
            return running < self.jobs
        if running < MIN_JOBS:
            return True
        if running >= MAX_JOBS or time.time() - self.last_start < STAGGER_S:
            return False
        self.sample()
        self.last_start = time.time()  # also after a "no": the next sample then covers a whole STAGGER_S
        mem = free_mem_gb()
        return self.busy < CPU_ROOM and (mem is None or mem > MEM_ROOM_GB)


def jobs_from_env():
    """BREAKS_JOBS: a number, or `auto` (the default) = None."""
    v = os.environ.get("BREAKS_JOBS", "auto").strip().lower()
    if v in ("", "auto"):
        return None
    if not v.isdigit() or int(v) < 1:
        raise SystemExit(f"BREAKS_JOBS={v}: a number from 1, or auto")
    return int(v)


def run_queue(todo, start, finish, order):
    """Runs every item of `todo`. `start(item)` -> a Popen-like object or None (skip it); `finish(item, process,
    seconds, timed_out)` gets its end; `order(item)` -> the smallest key goes first, asked again before every start.
    A process may carry `deadline_s`. Returns the highest number of runs at once."""
    gate, running, most = Gate(jobs_from_env()), [], 0
    todo = list(todo)
    try:
        while todo or running:
            for r in running[:]:
                item, p, t0 = r
                late = time.time() - t0 > getattr(p, "deadline_s", float("inf"))
                if p.poll() is None and not late:
                    continue
                if p.poll() is None:
                    p.kill()
                    p.wait()
                else:
                    late = False
                running.remove(r)
                finish(item, p, time.time() - t0, late)
            while todo and gate.open(len(running)):
                item = min(todo, key=order)
                todo.remove(item)
                p = start(item)
                if p is not None:
                    running.append((item, p, time.time()))
                    most = max(most, len(running))
            time.sleep(0.05)
    finally:
        for _, p, _ in running:  # an exception or Ctrl+C: leave no test server behind
            p.kill()
            try:
                p.wait(timeout=10)
            except subprocess.TimeoutExpired:
                pass
    return most
