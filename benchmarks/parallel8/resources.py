"""Linux CPU allocation, process-group accounting, and sampler metadata."""

from collections import defaultdict
from pathlib import Path
import os
import platform
import time


SAMPLE_NS = 10_000_000
PSS_SAMPLE_NS = 50_000_000
TICKS_PER_SECOND = os.sysconf("SC_CLK_TCK")


def read(path):
    try:
        return Path(path).read_text()
    except OSError:
        return ""


def cpu_list(text):
    result = set()
    for field in text.split(","):
        first, sep, last = field.partition("-")
        lo, hi = int(first), int(last) if sep else int(first)
        if lo < 0 or hi < lo:
            raise ValueError(f"invalid CPU list: {text}")
        result.update(range(lo, hi + 1))
    return result


def fields(text, sep=":"):
    parts = (line.partition(sep) for line in text.splitlines())
    return {left.strip(): right.strip() for left, delimiter, right in parts if delimiter}


def topology(allowed):
    info = {int(row["processor"]): row for block in read("/proc/cpuinfo").split("\n\n")
            if "processor" in (row := fields(block))}
    rows = []
    for cpu in sorted(allowed):
        base = Path("/sys/devices/system/cpu") / f"cpu{cpu}" / "topology"
        row = info.get(cpu, {})
        package = read(base / "physical_package_id").strip() or row.get("physical id")
        core = read(base / "core_id").strip() or row.get("core id")
        rows.append({"cpu": cpu, "package": package, "core": core,
                     "model": row.get("model name") or row.get("Processor"),
                     "microcode": row.get("microcode")})
    return rows


def choose_cpus(rows, supplied=None):
    allowed = {row["cpu"] for row in rows}
    if supplied is not None:
        if len(supplied) != 8 or not supplied <= allowed:
            raise ValueError("the comparison requires exactly eight distinct allowed CPUs")
        return sorted(supplied)
    if len(allowed) < 8:
        raise ValueError("the comparison requires at least eight allowed CPUs")
    chosen, seen, fallback = [], set(), []
    for row in rows:
        package, core = row["package"], row["core"]
        if package is None or core is None or (package, core) in seen:
            fallback.append(row["cpu"])
            continue
        seen.add((package, core))
        chosen.append(row["cpu"])
    return sorted((chosen + fallback)[:8])


def cgroup_dirs():
    memberships = {}
    for line in read("/proc/self/cgroup").splitlines():
        hierarchy, controllers, group = line.split(":", 2)
        if hierarchy == "0" and not controllers:
            memberships["cgroup2"] = Path(group)
        elif "cpu" in controllers.split(","):
            memberships["cgroup"] = Path(group)
    for line in read("/proc/self/mountinfo").splitlines():
        left, sep, right = line.partition(" - ")
        if not sep:
            continue
        kind, _, options = right.split(maxsplit=2)
        if kind not in memberships or (kind == "cgroup" and "cpu" not in options.split(",")):
            continue
        raw_root, raw_mount = left.split()[3:5]
        root, mount = (Path(value.replace("\\040", " ")) for value in (raw_root, raw_mount))
        member = memberships[kind]
        if not member.is_relative_to(root):
            # A cgroup namespace can report its mount root as /.
            if member != Path("/"):
                continue
            member = root
        path = mount / member.relative_to(root)
        while path.is_relative_to(mount):
            yield kind, path
            if path == mount:
                break
            path = path.parent


def cpu_control():
    quotas, stat_paths, readable = [], [], False
    for kind, path in cgroup_dirs():
        if kind == "cgroup2":
            raw = read(path / "cpu.max").split()
        else:
            raw = [read(path / "cpu.cfs_quota_us").strip(), read(path / "cpu.cfs_period_us").strip()]
        if len(raw) == 2 and all(raw):
            readable = True
            quota, period = raw
            if quota not in ("max", "-1"):
                quotas.append(int(quota) / int(period))
        if (path / "cpu.stat").is_file():
            stat_paths.append(path / "cpu.stat")
    effective = min(quotas) if quotas else None
    status = "limited" if quotas else "unlimited" if readable else "unavailable"
    return {"effective_quota_cpus": effective, "quota_status": status}, stat_paths


def throttling(paths):
    result = {}
    for path in paths:
        values = {key: int(value) for line in read(path).splitlines()
                  if len(words := line.split()) == 2 for key, value in [words]}
        if values:
            result[str(path)] = values
    return result


def throttle_delta(before, after):
    if not before or not after:
        return None
    return {path: {key: value - before[path][key] for key, value in counters.items()
                   if key in before[path]}
            for path, counters in after.items() if path in before}


def hardware(cpus=None):
    allowed = os.sched_getaffinity(0)
    rows = topology(allowed)
    mask = choose_cpus(rows, cpus)
    quota, stat_paths = cpu_control()
    capacity = quota["effective_quota_cpus"]
    if capacity is not None and capacity < 8:
        raise ValueError(f"effective cgroup quota is {capacity:g} CPUs, below the required eight")
    memory = fields(read("/proc/meminfo"))
    return {"cpu_mask": mask, "allowed_cpus": sorted(allowed), "cpu_topology": rows,
            "kernel": platform.release(), "architecture": platform.machine(),
            "ram": memory.get("MemTotal"), **quota,
            "throttling_available": bool(stat_paths)}, stat_paths


def pin(cpus):
    os.sched_setaffinity(0, cpus)
    verify_affinity(Path("/proc/self/status"), set(cpus))


def verify_affinity(path, mask):
    status = fields(read(path))
    allowed = status.get("Cpus_allowed_list")
    if allowed is None:
        return False
    if cpu_list(allowed) != mask:
        raise ValueError(f"unexpected task CPU affinity in {path}: {allowed}")
    return True


def kb(text):
    return int(text.split()[0]) if text else None


class ResourceSampler:
    def __init__(self, mask, started_ns, profile):
        self.mask = set(mask)
        self.started_ns = started_ns
        self.profile = profile
        self.next_ns = self.next_pss_ns = started_ns
        self.cpu_ns = 0
        self.rss_count = self.pss_count = 0
        self.missing_rss = self.missing_pss = 0
        self.peak_rss = self.peak_pss = None
        self.max_threads = 0
        self.affinity = defaultdict(set)
        self.ticks = {}
        self.samples = []

    def sample(self, pids, now):
        if not pids or now < self.next_ns:
            return
        measurement = time.thread_time_ns()
        self.next_ns = now + SAMPLE_NS
        take_pss = now >= self.next_pss_ns
        if take_pss:
            self.next_pss_ns = now + PSS_SAMPLE_NS
        rss, pss, sampled, count = [], [], [], 0
        for pid in pids:
            base = Path("/proc") / str(pid)
            status = fields(read(base / "status"))
            rss.append(kb(status.get("VmRSS")))
            if take_pss:
                pss.append(kb(fields(read(base / "smaps_rollup")).get("Pss")))
            try:
                tasks = list((base / "task").iterdir())
            except OSError:
                continue
            for task in tasks:
                tid = int(task.name)
                if tid not in self.affinity[pid] and verify_affinity(task / "status", self.mask):
                    self.affinity[pid].add(tid)
                _, sep, stat = read(task / "stat").rpartition(")")
                if sep and len(columns := stat.split()) > 12:
                    ticks = int(columns[11]) + int(columns[12])
                    self.ticks[pid, tid] = ticks
                    count += 1
                    if self.profile:
                        sampled.append({"pid": pid, "tid": tid, "cpu_ticks": ticks})
        self.max_threads = max(self.max_threads, count)
        if count > 8:
            raise ValueError(f"observed {count} solver threads; the comparison allows eight")
        self.rss_count, self.missing_rss, self.peak_rss = self.add(rss, self.rss_count, self.missing_rss, self.peak_rss)
        if take_pss:
            self.pss_count, self.missing_pss, self.peak_pss = self.add(pss, self.pss_count, self.missing_pss, self.peak_pss)
        if self.profile:
            self.samples.append({"ms": (now - self.started_ns) / 1e6, "threads": sampled,
                                 "rss_kb": self.total(rss), "pss_kb": self.total(pss)})
        self.cpu_ns += time.thread_time_ns() - measurement

    @staticmethod
    def total(values):
        return sum(values) if values and all(value is not None for value in values) else None

    @classmethod
    def add(cls, values, count, missing, peak):
        measured = cls.total(values)
        if measured is None:
            return count, missing + 1, peak
        return count + 1, missing, max(peak, measured) if peak is not None else measured

    def summary(self):
        return {"peak_rss_kb": self.peak_rss, "peak_pss_kb": self.peak_pss,
                "rss_samples": self.rss_count, "pss_samples": self.pss_count,
                "missing_rss_samples": self.missing_rss, "missing_pss_samples": self.missing_pss,
                "sampler_cpu_ms": self.cpu_ns / 1e6,
                "max_solver_threads": self.max_threads,
                "threads_with_cpu_ticks": sum(ticks > 0 for ticks in self.ticks.values()),
                "affinity_verified_threads": sum(map(len, self.affinity.values())),
                "thread_samples": self.samples if self.profile else None,
                "cpu_ticks_per_second": TICKS_PER_SECOND}
