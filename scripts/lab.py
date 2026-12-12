#!/usr/bin/env python3
"""Score `xpv look` against a served documentation site and its seeded `/lab/` cases.

Two corpora share one run:

* docs: real pages listed in the site's sitemap. There is no ground truth, so every
  defect is reported for triage, grouped by rule and by the backend of its figure.
* lab: cases listed in `<base>/lab/manifest.json`. Each case is one page showing one
  finding on one backend, as a `bad` page that must raise the finding or a `clean`
  twin that must raise nothing. The run prints a finding x backend matrix.

Usage: scripts/lab.py [--base URL] [--docs N] [--no-lab] [--only SUBSTR] [--jobs N]
"""

from __future__ import annotations

import argparse
import collections
import concurrent.futures
import json
import os
import pathlib
import re
import subprocess
import sys
import time
import urllib.parse
import urllib.request


def fetch_url_bytes(url: str) -> bytes:
    with urllib.request.urlopen(url, timeout=20) as resp:
        return resp.read()


def sitemap_paths(base: str) -> list[str]:
    index = fetch_url_bytes(f"{base}/sitemap-index.xml").decode()
    paths: list[str] = []
    for loc in re.findall(r"<loc>([^<]+)</loc>", index):
        sub = urllib.parse.urlparse(loc).path
        body = fetch_url_bytes(f"{base}{sub}").decode()
        paths += [urllib.parse.urlparse(u).path for u in re.findall(r"<loc>([^<]+)</loc>", body)]
    return [p for p in paths if not p.startswith("/lab/")]


def sample_docs(paths: list[str], per_section: int) -> list[str]:
    """Keeps every page outside `api/` plus `per_section` pages per api subpackage."""
    picked: list[str] = []
    seen: collections.Counter[str] = collections.Counter()
    for path in sorted(paths):
        parts = [p for p in path.split("/") if p]
        if not parts or parts[0] != "api":
            picked.append(path)
            continue
        key = "/".join(parts[:2])
        if seen[key] < per_section:
            seen[key] += 1
            picked.append(path)
    return picked


def slug_of(path: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", path.lower()).strip("-") or "home"


def run_look(xpv: str, url: str, shot: pathlib.Path) -> dict:
    started = time.monotonic()
    proc = subprocess.run(
        [xpv, "look", url, "--format", "json", "--screenshot", str(shot)],
        capture_output=True,
        text=True,
        timeout=180,
        check=False,
    )
    elapsed = time.monotonic() - started
    if proc.returncode != 0:
        return {"error": proc.stderr.strip()[-400:], "rc": proc.returncode, "seconds": elapsed}
    report = json.loads(proc.stdout)
    report["seconds"] = elapsed
    return report


def figure_of(report: dict, defect: dict) -> dict | None:
    figures = (report.get("dom_metrics") or {}).get("figures") or []
    idx = defect.get("figure")
    return figures[idx] if isinstance(idx, int) and 0 <= idx < len(figures) else None


def backend_of(report: dict, defect: dict) -> str:
    fig = figure_of(report, defect)
    return fig.get("backend", "unknown") if fig else "page"


def score_docs(results: dict[str, dict]) -> dict:
    by_rule: collections.Counter[str] = collections.Counter()
    by_rule_backend: collections.Counter[tuple[str, str]] = collections.Counter()
    by_page: dict[str, int] = {}
    examples: dict[str, list[str]] = collections.defaultdict(list)
    backends: collections.Counter[str] = collections.Counter()
    errors = {p: r["error"] for p, r in results.items() if "error" in r}
    for path, report in results.items():
        if "error" in report:
            continue
        for fig in (report.get("dom_metrics") or {}).get("figures") or []:
            backends[fig.get("backend", "unknown")] += 1
        by_page[path] = len(report["defects"])
        for d in report["defects"]:
            rule = d["rule_id"]
            by_rule[rule] += 1
            by_rule_backend[(rule, backend_of(report, d))] += 1
            if len(examples[rule]) < 4:
                examples[rule].append(f"{path} | {d['location'][:70]} | {d['measured'][:90]}")
    return {
        "pages": len(results),
        "errors": errors,
        "defects": sum(by_rule.values()),
        "figures_by_backend": dict(backends),
        "by_rule": dict(by_rule.most_common()),
        "by_rule_backend": {f"{r}|{b}": n for (r, b), n in by_rule_backend.most_common()},
        "worst_pages": dict(sorted(by_page.items(), key=lambda kv: -kv[1])[:10]),
        "examples": examples,
    }


def score_lab(cases: list[dict], results: dict[str, dict]) -> dict:
    rows = []
    for case in cases:
        report = results.get(case["path"], {"error": "not run"})
        if "error" in report:
            label = case.get("finding") or f"(clean {case.get('kind', '?')})"
            rows.append(
                {**case, "row": label, "outcome": "error", "emitted": [], "error": report["error"]}
            )
            continue
        emitted = sorted({d["rule_id"] for d in report["defects"]})
        expected = case.get("finding")
        if case["variant"] == "bad":
            outcome = "hit" if expected in emitted else "miss"
            noise = [r for r in emitted if r != expected]
        else:
            outcome = "clean" if not emitted else "false-alarm"
            noise = emitted
        label = expected or f"(clean {case.get('kind', '?')})"
        rows.append({**case, "row": label, "outcome": outcome, "emitted": emitted, "noise": noise})
    return {"cases": rows}


def print_docs(summary: dict) -> None:
    print(
        f"\n## docs: {summary['pages']} pages, {summary['defects']} defects, "
        f"{len(summary['errors'])} errors"
    )
    print(f"figures by backend: {summary['figures_by_backend']}")
    for rule, n in summary["by_rule"].items():
        split = {}
        for key, count in summary["by_rule_backend"].items():
            rule_id, backend = key.split("|", 1)
            if rule_id == rule:
                split[backend] = count
        print(f"  {rule:<30} {n:>6}  {split}")
        for ex in summary["examples"][rule][:2]:
            print(f"      {ex}")
    for path, err in list(summary["errors"].items())[:5]:
        print(f"  ERROR {path}: {err}")


def print_lab(summary: dict) -> None:
    rows = summary["cases"]
    backends = sorted({r["backend"] for r in rows})
    findings = sorted({r["row"] for r in rows})
    cell: dict[tuple[str, str], str] = {}
    for r in rows:
        key = (r["row"], r["backend"])
        mark = {"hit": "B", "miss": "b", "clean": "C", "false-alarm": "c", "error": "E"}[
            r["outcome"]
        ]
        cell[key] = cell.get(key, "") + mark
    print("\n## lab: B=bad caught, b=bad missed, C=clean quiet, c=clean flagged, E=error")
    print(f"{'finding':<36}" + "".join(f"{b[:11]:>12}" for b in backends))
    for f in findings:
        print(f"{f:<36}" + "".join(f"{cell.get((f, b), '.'):>12}" for b in backends))
    counts = collections.Counter(r["outcome"] for r in rows)
    bad = counts["hit"] + counts["miss"]
    clean = counts["clean"] + counts["false-alarm"]
    print(
        f"\nbad caught {counts['hit']}/{bad}, clean quiet {counts['clean']}/{clean}, "
        f"errors {counts['error']}"
    )
    noisy = [r for r in rows if r.get("noise")]
    for r in noisy[:25]:
        print(f"  noise {r['path']}: {r['noise']}")
    for r in rows:
        if r["outcome"] == "error":
            print(f"  ERROR {r['path']}: {r.get('error', '')[:200]}")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--base", default=os.environ.get("XPV_LAB_BASE", "http://127.0.0.1:3023"))
    ap.add_argument("--xpv", default=os.environ.get("XPV_BIN", "target/release/xpv"))
    ap.add_argument("--docs", type=int, default=3, help="api pages per subpackage (0 skips docs)")
    ap.add_argument("--no-lab", action="store_true")
    ap.add_argument("--only", default="", help="keep pages whose path contains this text")
    ap.add_argument("--jobs", type=int, default=6)
    args = ap.parse_args()
    base = args.base.rstrip("/")

    state_dir = (
        pathlib.Path(os.environ.get("XDG_STATE_HOME", pathlib.Path.home() / ".local/state"))
        / "xpv-lab"
    )
    run_dir = state_dir / time.strftime("%Y%m%dT%H%M%S")
    (run_dir / "shots").mkdir(parents=True, exist_ok=True)

    docs = sample_docs(sitemap_paths(base), args.docs) if args.docs > 0 else []
    cases: list[dict] = []
    if not args.no_lab:
        try:
            cases = json.loads(fetch_url_bytes(f"{base}/lab/manifest.json"))["cases"]
        except OSError as exc:
            print(f"lab manifest unavailable at {base}/lab/manifest.json: {exc}", file=sys.stderr)
    paths = [p for p in docs + [c["path"] for c in cases] if args.only in p]
    cases = [c for c in cases if args.only in c["path"]]
    docs = [p for p in docs if args.only in p]
    print(f"run {run_dir}: {len(docs)} docs pages, {len(cases)} lab cases, {args.jobs} jobs")

    results: dict[str, dict] = {}
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        futures = {}
        for path in paths:
            shot = run_dir / "shots" / f"{slug_of(path)}.png"
            futures[pool.submit(run_look, args.xpv, base + path, shot)] = path
        for fut in concurrent.futures.as_completed(futures):
            results[futures[fut]] = fut.result()

    out = {"base": base, "xpv": args.xpv}
    if docs:
        out["docs"] = score_docs({p: results[p] for p in docs})
        print_docs(out["docs"])
    if cases:
        out["lab"] = score_lab(cases, results)
        print_lab(out["lab"])
    (run_dir / "summary.json").write_text(json.dumps(out, indent=2))
    (run_dir / "reports.json").write_text(json.dumps(results))
    latest = state_dir / "latest"
    if latest.is_symlink() or latest.exists():
        latest.unlink()
    latest.symlink_to(run_dir)
    print(f"\nwrote {run_dir}/summary.json")
    return 0


if __name__ == "__main__":
    sys.exit(main())
