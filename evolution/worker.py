"""Bounded native build and solver processes for offline campaigns."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
PUBLIC = ROOT / "benchmarks" / "public"
sys.path.insert(0, str(PUBLIC))
from bench import rust_result, verify_routes  # Independent benchmark checker.


def digest(data):
    return hashlib.sha256(data).hexdigest()


def sha(path):
    return digest(path.read_bytes())


def identity(record):
    return digest(json.dumps(record, sort_keys=True, separators=(",", ":")).encode())


def atomic_write(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as output:
        output.write(data)
        output.flush()
        os.fsync(output.fileno())
        temp = Path(output.name)
    temp.replace(path)


def atomic_json(path, value):
    atomic_write(path, (json.dumps(value, sort_keys=True, indent=2, allow_nan=False) + "\n").encode())


def environment():
    allowed = ("PATH", "HOME", "LD_LIBRARY_PATH", "CARGO_HOME", "RUSTUP_HOME", "RUSTC",
               "CARGO_BUILD_RUSTC", "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER")
    env = {key: os.environ[key] for key in allowed if key in os.environ}
    env.update({"CARGO_NET_OFFLINE": "true", "LC_ALL": "C", "RUSTFLAGS": "",
                "RUST_BACKTRACE": "0", "CARGO_BUILD_JOBS": "1"})
    return env


def run(command, timeout, cpu, env=None, cwd=ROOT):
    command = [str(x) for x in command]
    effective = ["taskset", "-c", str(cpu), *command]
    started = time.monotonic()
    with tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
        with subprocess.Popen(effective, cwd=cwd, env=environment() if env is None else env,
                              stdout=stdout, stderr=stderr, start_new_session=True) as proc:
            timed_out = False
            try:
                while True:
                    pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
                    if pid:
                        break
                    if time.monotonic() - started > timeout:
                        timed_out = True
                        os.killpg(proc.pid, signal.SIGKILL)
                        _, status, usage = os.wait4(proc.pid, 0)
                        break
                    time.sleep(0.005)
            except BaseException:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                _, status, _ = os.wait4(proc.pid, 0)
                proc.returncode = os.waitstatus_to_exitcode(status)
                raise
            proc.returncode = os.waitstatus_to_exitcode(status)
        stdout.seek(0)
        stderr.seek(0)
        return {
            "command": command, "cpu": cpu, "returncode": proc.returncode,
            "timeout": timed_out, "wall_seconds": time.monotonic() - started,
            "cpu_seconds": usage.ru_utime + usage.ru_stime,
            "peak_rss_kib": usage.ru_maxrss,
            "rss_measurement": "wait4 (includes forked worker RSS floor)",
            "stdout": stdout.read().decode("utf-8", errors="replace"),
            "stderr": stderr.read().decode("utf-8", errors="replace"),
        }


def process_status(process):
    if process["timeout"]:
        return "timeout"
    if process["returncode"] < 0:
        return "crash"
    return "ok" if process["returncode"] == 0 else "error"


def fields(line):
    return dict(word.split("=", 1) for word in line.split() if "=" in word)


def build(source, root, source_hash, cpu, timeout):
    target = root / "cargo-target"
    binary = root / "binaries" / source_hash
    env = environment()
    env["CARGO_TARGET_DIR"] = str(target)
    env["AILS_CANDIDATE_FILE"] = str(source)
    compiler = run(["cargo", "build", "--offline", "--locked", "--release", "--bin", "ails-rust"],
                   timeout, cpu, env, cwd=root / "engine")
    status = process_status(compiler)
    result = {"status": status if status != "error" else "compile_failure", "compiler": compiler}
    if status != "ok":
        return result
    temp = binary.with_suffix(".tmp")
    shutil.copyfile(target / "release" / "ails-rust", temp)
    temp.chmod(0o755)
    temp.replace(binary)
    info = run([binary, "candidate-info", "designed"], 10, cpu)
    check = run([binary, "candidate-check", "designed"], 10, cpu)
    compiled_source = run([binary, "candidate-source", "designed"], 10, cpu)
    result.update({"binary_sha256": sha(binary), "candidate_info": info, "selector_check": check,
                   "compiled_source": compiled_source,
                   "compiled_rust_sha256": digest(compiled_source["stdout"].encode())})
    if (process_status(info) != "ok"
            or fields(info["stdout"]).get("candidate_sha256") != source_hash):
        result["status"] = "binary_identity_failure"
    elif process_status(compiled_source) != "ok" or not compiled_source["stdout"].strip():
        result["status"] = "compiled_source_failure"
    elif process_status(check) != "ok":
        result["status"] = ("selector_check_failure" if process_status(check) == "error"
                            else process_status(check))
    return result


def solve(binary, case, seed, budget, cpu, timeout):
    flag = "--iterations" if budget["mode"] == "iterations" else "--time-ms"
    amount = case["limit"]
    command = [binary, "solve", case["path"], "--selector", "designed", flag, amount,
               "--seed", seed]
    if case["fleet"] is not None:
        command.extend(("--exact-routes" if case["fleet_policy"] == "exactly" else "--max-routes",
                        case["fleet"], "--restarts", case["restarts"]))
    if case["previous"] is not None:
        command.extend(("--previous", case["previous"]))
    process = run(command, timeout, cpu)
    result = {"process": process, "status": process_status(process)}
    if result["status"] in {"timeout", "crash"}:
        return result
    diagnostics = fields(process["stderr"])
    if process["returncode"] == 5 or diagnostics.get("selector_failures", "0") != "0":
        return {**result, "status": "invalid_selector", "diagnostics": diagnostics}
    if process["returncode"] in (3, 4):
        return {**result, "status": "no_feasible", "diagnostics": diagnostics}
    if process["returncode"] != 0:
        return {**result, "status": "solver_error", "diagnostics": diagnostics}
    try:
        if diagnostics.get("selector_calls", "0") == "0":
            raise ValueError("candidate selector was never exercised")
        if diagnostics.get("selector_fallbacks", "0") != "0":
            raise ValueError("designed selector used a fallback")
        if budget["mode"] == "iterations" and int(diagnostics.get("iterations", -1)) != amount:
            raise ValueError("solver did not finish its iteration budget")
        if budget["mode"] != "iterations" and case["fleet"] is not None:
            if float(diagnostics.get("end_to_end_ms", "inf")) > amount:
                raise ValueError("dispatch returned after its deadline")
        routes, claim, metrics = rust_result(process["stdout"], process["stderr"])
        if not process["stdout"].splitlines()[-1].startswith("cost "):
            raise ValueError("route output is missing its final cost line")
        labels = [int(line.split()[1]) for line in process["stdout"].splitlines()
                  if line.startswith("route ")]
        if labels != list(range(1, len(routes) + 1)):
            raise ValueError("vehicle identifiers are out of order")
        if case["fleet"] is not None:
            if len(routes) > case["fleet"] or (case["fleet_policy"] == "exactly"
                                               and len(routes) != case["fleet"]):
                raise ValueError("number of routes violates fleet contract")
        if "problem" in case:
            problem = case["problem"]
            checked_cost = problem.check(problem.internal(routes))
            if checked_cost != claim:
                raise ValueError(f"claimed objective {claim}, independently recomputed {checked_cost}")
        else:
            checked_cost = verify_routes(case["coords"], case["demand"], case["capacity"], routes, claim)
    except (ValueError, KeyError) as error:
        return {**result, "status": "invalid_output", "checker_error": str(error)}
    score = checked_cost if case["reference_cost"] is None else (
        100 * (checked_cost - case["reference_cost"]) / case["reference_cost"])
    return {**result, "cost": checked_cost, "score": score, "vehicles": len(routes),
            "routes_sha256": digest(process["stdout"].encode()), "metrics": metrics,
            "checker": "independent Python rounded EUC_2D coverage/capacity/fleet/cost"}
