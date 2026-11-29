#!/usr/bin/env python3
"""Opt-in developer-only evaluation against real MCP wire servers.

No provider credentials are stored or required by the production gateway.
Commands are explicit local executables, not shell fragments. Model adapters
receive full live tool schemas and a conversation; judge adapters receive
the rubric, fixture reference, observed tool results and final answer.
"""
import hashlib
import json
import os
from pathlib import Path
import shlex
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request

BASELINE = "5af17545640c0d84c1669ee1201557c117e7ccce"
CORPUS = Path("crates/beacon-mcp/tests/fixtures/eval-scenarios.json")
REPORT = Path("docs/ai-first/release-evidence.json")
VERSION = "2026-07-28"


def source_fingerprint():
    """Fingerprint tracked checkout contents except the evidence itself."""
    paths = subprocess.check_output(["git", "ls-files", "-z"]).split(b"\0")
    h = hashlib.sha256()
    for path in sorted(filter(None, paths)):
        p = Path(os.fsdecode(path))
        if p == REPORT:
            continue
        data = p.read_bytes()
        h.update(len(path).to_bytes(8, "big") + path)
        h.update(len(data).to_bytes(8, "big") + data)
    return h.hexdigest()


def corpus():
    items = [s for s in json.loads(CORPUS.read_text()) if s.get("kind", "tool") == "tool"]
    if len(items) < 100 or len({s["id"] for s in items}) != len(items):
        raise ValueError("invalid evaluation corpus")
    return items


def rpc(url, method, params=None):
    params = dict(params or {})
    params["_meta"] = {
        "io.modelcontextprotocol/protocolVersion": VERSION,
        "io.modelcontextprotocol/clientInfo": {"name": "eval-ab", "version": "2"},
        "io.modelcontextprotocol/clientCapabilities": {},
    }
    headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "MCP-Protocol-Version": VERSION,
        "Mcp-Method": method,
    }
    if method == "tools/call":
        headers["Mcp-Name"] = params["name"]
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    req = urllib.request.Request(url, data=body.encode(), headers=headers)
    with urllib.request.urlopen(req, timeout=30) as response:
        if response.headers.get_content_type() == "text/event-stream":
            for line in response:
                if line.startswith(b"data:"):
                    value = json.loads(line[5:])
                    if value.get("id") == 1:
                        return value
            raise ValueError("MCP stream ended without a response")
        return json.load(response)


def reset(url):
    req = urllib.request.Request(url.rstrip("/") + "/__eval_reset", method="POST", data=b"")
    with urllib.request.urlopen(req, timeout=5) as response:
        if response.status != 204:
            raise ValueError("fixture reset failed")


def catalog(url, count):
    discovery = rpc(url, "server/discover")
    if "error" in discovery:
        raise ValueError("discovery failed")
    descriptors = rpc(url, "tools/list")["result"]["tools"]
    if len(descriptors) != count or len({t["name"] for t in descriptors}) != count:
        raise ValueError(f"expected {count} actual tools")
    if not all(t.get("description") and isinstance(t.get("inputSchema"), dict) for t in descriptors):
        raise ValueError("missing live tool descriptions or schemas")
    return discovery, descriptors


def adapter(command, value):
    out = subprocess.run(
        shlex.split(command), input=json.dumps(value), text=True, capture_output=True,
        timeout=60, check=True,
    )
    if len(out.stdout) > 1_000_000:
        raise ValueError("adapter response too large")
    result = json.loads(out.stdout)
    if not isinstance(result, dict):
        raise ValueError("adapter must return a JSON object")
    return result


def agent(url, discovery, tools, prompt, settings):
    names = {t["name"] for t in tools}
    messages = [{"role": "user", "content": prompt}]
    calls = []
    for _ in range(13):
        reply = adapter(os.environ["BEACON_EVAL_MODEL_CMD"], {
            "model": os.environ["BEACON_EVAL_MODEL_ID"], "settings": settings,
            "discovery": discovery, "tools": tools, "messages": messages,
        })
        if reply.get("type") == "final" and isinstance(reply.get("answer"), str):
            return reply["answer"], calls
        if reply.get("type") != "tool_call" or len(calls) >= 12:
            raise ValueError("invalid model action or tool budget exhausted")
        name, args = reply.get("name"), reply.get("arguments")
        if name not in names or not isinstance(args, dict) or len(json.dumps(args)) > 16384:
            raise ValueError("invalid tool call")
        result = rpc(url, "tools/call", {"name": name, "arguments": args})
        calls.append({"name": name, "arguments": args, "result": result})
        messages.extend([
            {"role": "assistant", "tool_call": {"name": name, "arguments": args}},
            {"role": "tool", "name": name, "content": result},
        ])
    raise ValueError("no final answer")


def verify(report):
    """Fail closed: every corpus item must have >=3 trials in both arms."""
    if report.get("status") != "PASS" or report.get("synthetic") is not False:
        raise ValueError("real model evidence is BLOCKED")
    if report.get("source_sha256") != source_fingerprint() or report.get("baseline") != BASELINE:
        raise ValueError("evidence does not match this checkout or pinned baseline")
    if not report.get("model") or not report.get("judge") or not isinstance(report.get("settings"), dict):
        raise ValueError("missing model metadata")
    ids = {s["id"] for s in corpus()}
    trials = report["trials_per_scenario"]
    if type(trials) is not int or trials < 3:
        raise ValueError("insufficient trials")
    for arm, count in (("baseline", 55), ("candidate", 14)):
        data = report["arms"][arm]
        if len(data["catalog"]) != count or len(set(data["catalog"])) != count:
            raise ValueError("invalid catalog evidence")
        rows = data["rows"]
        expected = {(sid, n) for sid in ids for n in range(trials)}
        actual = {(r["id"], r["trial"]) for r in rows}
        if actual != expected or len(rows) != len(expected):
            raise ValueError("missing or duplicate trials")
        for r in rows:
            if not all(type(r[k]) is bool for k in ("choice", "complete", "unsupported_claim")):
                raise ValueError("invalid trial score")
            if not isinstance(r.get("answer"), str) or not isinstance(r.get("calls"), list):
                raise ValueError("missing observed trial output")
        if arm == "candidate":
            for axis in ("choice", "complete"):
                if sum(r[axis] for r in rows) * 100 < len(rows) * 95:
                    raise ValueError(f"candidate failed {axis} gate")
            if any(r["unsupported_claim"] for r in rows):
                raise ValueError("unsupported candidate claim")
    return True


def run():
    settings = json.loads(os.environ["BEACON_EVAL_SETTINGS"])
    if not isinstance(settings, dict):
        raise ValueError("settings must be an object")
    trials = int(os.environ.get("BEACON_EVAL_TRIALS", "3"))
    if not 3 <= trials <= 10:
        raise ValueError("trials must be 3–10")
    baseline = Path(os.environ["BEACON_EVAL_BASELINE_DIR"]).resolve()
    head = subprocess.check_output(["git", "-C", str(baseline), "rev-parse", "HEAD"], text=True).strip()
    if head != BASELINE or subprocess.check_output(["git", "-C", str(baseline), "status", "--porcelain"]):
        raise ValueError("baseline must be a clean checkout at pinned SHA")
    report = {
        "status": "BLOCKED", "synthetic": False, "baseline": BASELINE,
        "source_sha256": source_fingerprint(), "model": os.environ["BEACON_EVAL_MODEL_ID"],
        "judge": os.environ["BEACON_EVAL_JUDGE_ID"], "settings": settings,
        "trials_per_scenario": trials, "arms": {},
    }
    output = Path(os.environ["BEACON_EVAL_REPORT"])
    output.write_text(json.dumps(report, indent=2) + "\n")
    subprocess.run(["cargo", "+1.99.1", "build", "--release", "--locked", "--manifest-path",
                    str(baseline / "rust/Cargo.toml")], check=True, timeout=900)
    # Reserve a loopback port; the baseline is a separate actual executable.
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    baseline_url = f"http://127.0.0.1:{port}/"
    env = dict(os.environ, HOST="127.0.0.1", PORT=str(port),
               BEACON_BASE_URL=os.environ["BEACON_EVAL_BASELINE_FIXTURE"],
               BEACON_SUBSCRIPTIONS_ENABLED="false", BEACON_SUBSCRIPTIONS_TRAFFIC_ENABLED="false")
    env.pop("BEACON_WS_URL", None)
    process = subprocess.Popen([str(baseline / "rust/target/release/beacon-mcp-rust")],
                               env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(100):
            if process.poll() is not None:
                raise ValueError("baseline exited")
            try:
                with urllib.request.urlopen(baseline_url + "healthz", timeout=1):
                    break
            except OSError:
                time.sleep(.1)
        else:
            raise ValueError("baseline failed to start")
        oracle_url = os.environ["BEACON_EVAL_ORACLE_URL"]
        oracle_fixture = os.environ["BEACON_EVAL_ORACLE_FIXTURE"]
        for arm, url, fixture, count in (
            ("baseline", baseline_url, os.environ["BEACON_EVAL_BASELINE_FIXTURE"], 55),
            ("candidate", os.environ["BEACON_EVAL_CANDIDATE_URL"],
             os.environ["BEACON_EVAL_CANDIDATE_FIXTURE"], 14),
        ):
            discovery, tools = catalog(url, count)
            rows = []
            report["arms"][arm] = {"catalog": [t["name"] for t in tools], "rows": rows}
            for item in corpus():
                reset(oracle_fixture)
                reference = rpc(oracle_url, "tools/call", {"name": item["tool"], "arguments": item["args"]})
                for n in range(trials):
                    reset(fixture)
                    start = time.monotonic()
                    try:
                        answer, calls = agent(url, discovery, tools, item["prompt"], settings)
                        # No catalog identity, oracle tool names or expected
                        # arguments are sent to the model. The judge scores
                        # semantic relevance and the FINAL answer, not strings
                        # in a tool response. Clarification is valid when the
                        # prompt genuinely lacks a required identifier.
                        score = adapter(os.environ["BEACON_EVAL_JUDGE_CMD"], {
                            "model": report["judge"], "prompt": item["prompt"],
                            "rubric": item["expect"], "reference": reference,
                            "answer": answer, "calls": calls,
                            "instruction": "Return JSON booleans choice, complete, unsupported_claim. "
                            "Accept semantically equivalent tool sequences. Judge the final answer "
                            "against observed data and fixture reference; flag invented claims, "
                            "including treating an unknown entity as verified. Do not equate "
                            "a successful tool response with a complete final answer.",
                        })
                        if not all(type(score.get(k)) is bool for k in ("choice", "complete", "unsupported_claim")):
                            raise ValueError("invalid judge response")
                    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
                        answer, calls = "", []
                        score = {"choice": False, "complete": False, "unsupported_claim": False,
                                 "error_type": type(error).__name__}
                    rows.append({"id": item["id"], "trial": n, "answer": answer, "calls": calls,
                                 "elapsed_ms": round((time.monotonic()-start)*1000), **score})
                    output.write_text(json.dumps(report, indent=2) + "\n")
        report["status"] = "PASS"
        try:
            verify(report)
        except ValueError:
            report["status"] = "FAIL"
            raise
        finally:
            output.write_text(json.dumps(report, indent=2) + "\n")
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


if __name__ == "__main__":
    if sys.argv[1:] == ["--verify-release"]:
        verify(json.loads(REPORT.read_text()))
        print("Model release evidence matches checkout; maintainer review still required.")
    elif not sys.argv[1:]:
        run()
    else:
        raise SystemExit("usage: eval-model-ab.py [--verify-release]")
