# /// script
# requires-python = ">=3.13"
# dependencies = ["plotly>=6", "altair>=5", "great-tables>=0.17", "pandas>=2", "matplotlib>=3.9"]
# ///
"""Falsify xpv's book-to-enforcement fidelity with named boundary tables.

Each section is one table of real `xpv look` runs whose expected outcome comes from an
external oracle: a CLI exit code, a WCAG 2.1 contrast ratio, the rendered DOM result for
the same file, a book passage, or the embedded catalog served by `xpv book`.

Usage: uv run --script scripts/fidelity.py [SECTION ...]
Sections: gate, ast, color, tiers, starters, checklist (default: all).
Rendered rows need headless Chrome; the script's own environment supplies python3 with
plotly, altair, great-tables, pandas and matplotlib to xpv's Python harness.
"""

from __future__ import annotations

import json
import os
import pathlib
import subprocess
import sys
import tempfile
from collections import defaultdict
from dataclasses import dataclass, field

TIER_RANK = {"ugly": 0, "bad": 1, "wrong": 2}


@dataclass
class Run:
    rc: int
    stdout: str
    stderr: str
    report: dict = field(default_factory=dict)


def look(xpv: str, target: pathlib.Path, *args: str) -> Run:
    env = dict(os.environ)
    env["PATH"] = f"{pathlib.Path(sys.executable).parent}{os.pathsep}{env.get('PATH', '')}"
    proc = subprocess.run(
        [xpv, "look", str(target), *args],
        capture_output=True,
        text=True,
        timeout=240,
        check=False,
        env=env,
    )
    report: dict = {}
    if "json" in args and proc.stdout.strip().startswith("{"):
        report = json.loads(proc.stdout)
    return Run(proc.returncode, proc.stdout, proc.stderr, report)


def count(run: Run, rule: str) -> int:
    return sum(d["rule_id"] == rule for d in run.report.get("defects", []))


class Section:
    def __init__(self, name: str, tmp: pathlib.Path, xpv: str) -> None:
        self.name = name
        self.xpv = xpv
        self.tmp = tmp
        self.failures: list[str] = []
        self.rows = 0

    def write(self, name: str, text: str) -> pathlib.Path:
        path = self.tmp / name
        path.write_text(text)
        return path

    def expect(self, row: str, ok: object, detail: object = "") -> None:
        self.rows += 1
        if not ok:
            self.failures.append(f"FAIL {self.name}/{row}: {str(detail)[:300]}")


# ----------------------------------------------------------------------------- gate
GATE_FILES = {
    "bad_bar.py": "import plotly.express as px\n"
    "fig = px.bar(x=['a', 'b'], y=[11, 12], range_y=[10, 13])\n",
    "ugly_table.tsx": "import { useReactTable } from '@tanstack/react-table';\n"
    "export const T = () => (<figure><table className='w-full'><tbody>"
    "<tr className='even:bg-gray-50'><td>a</td></tr></tbody></table>"
    "<figcaption>Source: ENTSO-E</figcaption></figure>);\n",
    "clean_line.py": "import plotly.express as px\n"
    "fig = px.line(x=[1, 2, 3], y=[3, 1, 2], title='Revenue')\n"
    "fig.add_annotation(text='Source: ENTSO-E', showarrow=False)\n",
    "util.py": "def add(a, b):\n    return a + b\n",
}
# (row, file, args, expected rc, text expected on stdout+stderr)
GATE_ROWS = [
    ("no flag keeps exit 0", "bad_bar.py", ["--static-only"], 0, ""),
    (
        "wrong defect fails --fail-on wrong",
        "bad_bar.py",
        ["--static-only", "--fail-on", "wrong"],
        1,
        "gate failed",
    ),
    (
        "ugly defect passes --fail-on bad",
        "ugly_table.tsx",
        ["--static-only", "--fail-on", "bad"],
        0,
        "",
    ),
    (
        "ugly defect fails --fail-on ugly",
        "ugly_table.tsx",
        ["--static-only", "--fail-on", "ugly"],
        1,
        "gate failed",
    ),
    (
        "non-visual file is not evaluated",
        "util.py",
        ["--static-only", "--fail-on", "wrong"],
        1,
        "not evaluated",
    ),
    ("not evaluated is printed without the flag", "util.py", ["--static-only"], 0, "not evaluated"),
]


def section_gate(s: Section) -> None:
    files = {name: s.write(name, text) for name, text in GATE_FILES.items()}
    for row, name, args, rc, text in GATE_ROWS:
        run = look(s.xpv, files[name], *args)
        s.expect(
            row,
            run.rc == rc and text in run.stdout + run.stderr,
            (run.rc, run.stdout[-200:], run.stderr[-200:]),
        )
    clean = look(s.xpv, files["clean_line.py"], "--static-only", "--format", "json")
    applied = clean.report.get("applied_rules", [])
    s.expect(
        "static pass is recorded in applied_rules",
        "missing-source" in applied and count(clean, "missing-source") == 0,
        applied,
    )
    s.expect(
        "summary.applied counts applied rules",
        clean.report.get("summary", {}).get("applied") == len(applied),
        clean.report.get("summary"),
    )
    tsx = s.write(
        "starter.tsx",
        subprocess.check_output([s.xpv, "init", "--lang", "ts", "--lib", "recharts"], text=True),
    )
    run = look(s.xpv, tsx, "--fail-on", "ugly")
    s.expect(
        "rendered tsx placeholder is not evaluated",
        run.rc == 1 and "not evaluated" in run.stdout + run.stderr,
        (run.rc, run.stdout[-200:]),
    )


# ------------------------------------------------------------------------------ ast
# (row, file, source, rule, expected count) under --static-only. Oracle: the rendered DOM
# verdict for the same chart (p1, p5, p7 were confirmed rendered in the audit).
AST_ROWS = [
    (
        "scatter range beside unrelated bar",
        "scatter_beside_bar.py",
        (
            "import plotly.express as px\nbars = px.bar(x=['a'], y=[1])\n"
            "sc = px.scatter(x=[1, 2], y=[6, 7], range_y=[5, 10], log_x=True)\n"
        ),
        "non-zero-baseline",
        0,
    ),
    ("log_x on scatter beside unrelated bar", "scatter_beside_bar.py", None, "log-scale-bars", 0),
    (
        "bar range_y",
        "bar_range.py",
        "import plotly.express as px\nfig = px.bar(x=['a', 'b'], y=[11, 12], range_y=[10, 13])\n",
        "non-zero-baseline",
        1,
    ),
    (
        "aliased multiline bar then update_yaxes range",
        "alias_bar.py",
        (
            "import plotly.express as pe\nfig = pe.bar(\n    x=['a', 'b'],\n    y=[10, 11],\n)\n"
            "fig.update_yaxes(\n    range=[9, 13],\n)\n"
        ),
        "non-zero-baseline",
        1,
    ),
    (
        "make_subplots secondary_y dict",
        "subplots.py",
        (
            "import plotly.express as px\nfrom plotly.subplots import make_subplots\n"
            "fig = make_subplots(specs=[[{'secondary_y':\n    True}]])\n"
        ),
        "dual-axis",
        1,
    ),
    (
        "matplotlib bar with set_ylim",
        "mpl_bar.py",
        (
            "import matplotlib.pyplot as plt\nfig, ax = plt.subplots()\n"
            "ax.bar(['a', 'b', 'c'], [50, 52, 51])\nax.set_ylim(48, 53)\n"
        ),
        "non-zero-baseline",
        1,
    ),
    (
        "matplotlib line with set_ylim",
        "mpl_line.py",
        (
            "import matplotlib.pyplot as plt\nfig, ax = plt.subplots()\n"
            "ax.plot([1, 2, 3], [50, 52, 51])\nax.set_ylim(48, 53)\n"
        ),
        "non-zero-baseline",
        0,
    ),
    (
        "dict log axis on bar",
        "dict_log.py",
        (
            "import plotly.graph_objects as go\n"
            "fig = go.Figure(go.Bar(x=['a', 'b'], y=[1, 1000]))\n"
            "fig.update_layout(yaxis={'type': 'log'})\n"
        ),
        "log-scale-bars",
        1,
    ),
    (
        "yaxis_type log on bar",
        "yaxis_type.py",
        (
            "import plotly.express as px\nfig = px.bar(x=['a', 'b'], y=[1, 1000])\n"
            "fig.update_layout(yaxis_type='log')\n"
        ),
        "log-scale-bars",
        1,
    ),
    (
        "commented-out pie",
        "comment_pie.py",
        (
            "import plotly.express as px\n# px.pie(df, values='v')\n"
            "fig = px.line(x=[1, 2], y=[1, 2])\n"
        ),
        "pie-chart",
        0,
    ),
    (
        "nested go.Pie",
        "nested_pie.py",
        (
            "import plotly.graph_objects as go\nfig = go.Figure()\n"
            "fig.add_trace(go.Pie(labels=['a', 'b'], values=[1, 2]))\n"
        ),
        "pie-chart",
        1,
    ),
    (
        "data URI string is not a source note",
        "data_uri.py",
        (
            "import plotly.express as px\nURL = 'data:image/png;base64,AAAA'\n"
            "fig = px.line(x=[1, 2, 3], y=[3, 1, 2], title='Revenue')\n"
        ),
        "missing-source",
        1,
    ),
    (
        "recharts line domain beside bar",
        "two_charts.tsx",
        (
            "import { BarChart, Bar, LineChart, Line, XAxis, YAxis } from 'recharts';\n"
            "export const D = ({ data, trend }) => (<figure>\n"
            "  <BarChart width={600} height={300} data={data}>\n    <YAxis />\n"
            "    <Bar dataKey='v' />\n  </BarChart>\n"
            "  <LineChart width={600} height={300} data={trend}>\n"
            "    <XAxis dataKey='year' type='number' domain={[1990, 2025]} />\n"
            "    <YAxis domain={[40, 60]} />\n    <Line dataKey='v' />\n  </LineChart>\n"
            "  <figcaption>Source: ENTSO-E</figcaption>\n</figure>);\n"
        ),
        "non-zero-baseline",
        0,
    ),
    ("one YAxis in each of two charts", "two_charts.tsx", None, "dual-axis", 0),
    (
        "recharts bar multiline domain",
        "multiline.tsx",
        (
            "import { BarChart, Bar, YAxis } from 'recharts';\n"
            "export const C = ({ data }) => (<figure>\n"
            "  <BarChart width={600} height={300} data={data}>\n"
            "    <YAxis\n      domain={\n        [50, 100]\n      }\n    />\n"
            "    <Bar dataKey='v' />\n"
            "  </BarChart>\n  <figcaption>Source: ENTSO-E</figcaption>\n</figure>);\n"
        ),
        "non-zero-baseline",
        1,
    ),
    (
        "recharts two YAxis in one bar chart",
        "dual.tsx",
        (
            "import { BarChart, Bar, YAxis } from 'recharts';\n"
            "export const C = ({ data }) => (<figure>\n  <BarChart data={data}>\n"
            "    <YAxis yAxisId='l' />\n    <YAxis yAxisId='r' orientation='right' />\n"
            "    <Bar dataKey='v' yAxisId='l' />\n  </BarChart>\n"
            "  <figcaption>Source: ENTSO-E</figcaption>\n</figure>);\n"
        ),
        "dual-axis",
        1,
    ),
]


def section_ast(s: Section) -> None:
    files: dict[str, pathlib.Path] = {}
    for row, name, source, rule, want in AST_ROWS:
        if source is not None:
            files[name] = s.write(name, source)
        run = look(s.xpv, files[name], "--static-only", "--format", "json")
        got = count(run, rule)
        s.expect(row, got == want, f"{rule}: got {got}, want {want}; {run.report.get('defects')}")


# ---------------------------------------------------------------------------- color
# (row, svg text element, flagged?) Oracle: WCAG 2.1 SC 1.4.3 ratio of the composited
# text colour against the pixels behind it; large scale = 24px, or 18.66px when bold.
COLOR_ROWS = [
    (
        "20% alpha black (1.61:1)",
        '<text x="20" y="30" font-size="14" fill="rgba(0,0,0,0.2)">alpha twenty label</text>',
        True,
    ),
    (
        "oklch light grey (about 1.2:1)",
        '<text x="20" y="60" font-size="14" style="fill: oklch(0.93 0 0)">oklch grey label</text>',
        True,
    ),
    (
        "4-digit hex alpha",
        '<text x="20" y="90" font-size="14" fill="#0003">short hex label</text>',
        True,
    ),
    (
        "fill-opacity 0.25 black",
        (
            '<text x="20" y="120" font-size="14" fill="#000" '
            'fill-opacity="0.25">fill opacity label</text>'
        ),
        True,
    ),
    (
        "20px regular #949494 (3.03:1)",
        '<text x="20" y="150" font-size="20" fill="#949494">twenty regular label</text>',
        True,
    ),
    (
        "20px bold #949494 (3.03:1, large)",
        (
            '<text x="20" y="180" font-size="20" font-weight="700" '
            'fill="#949494">twenty bold label</text>'
        ),
        False,
    ),
    (
        "24px regular #949494 (3.03:1, large)",
        '<text x="20" y="210" font-size="24" fill="#949494">twenty four label</text>',
        False,
    ),
    (
        "light grey control (1.32:1)",
        '<text x="20" y="240" font-size="14" fill="#e0e0e0">control grey label</text>',
        True,
    ),
    (
        "white on blue rect (4.82:1)",
        (
            '<rect x="300" y="250" width="260" height="40" fill="#1f77b4"/>'
            '<text x="310" y="275" font-size="14" fill="#ffffff">white on blue label</text>'
        ),
        False,
    ),
    (
        "dark on dark rect (1.1:1)",
        (
            '<rect x="300" y="200" width="260" height="40" fill="#222222"/>'
            '<text x="310" y="225" font-size="14" fill="#333333">dark on dark label</text>'
        ),
        True,
    ),
]


def section_color(s: Section) -> None:
    body = "".join(svg for _, svg, _ in COLOR_ROWS)
    page = s.write(
        "colors.html",
        "<!doctype html><html><body style='background:#fff'><figure>"
        f"<svg width='600' height='300' viewBox='0 0 600 300'>{body}</svg>"
        "<figcaption>Source: fixture.</figcaption></figure></body></html>",
    )
    run = look(s.xpv, page, "--format", "json")
    defects = run.report.get("defects", [])
    flagged = " ".join(d["measured"] for d in defects if d["rule_id"] == "low-contrast")
    for row, svg, want in COLOR_ROWS:
        label = svg.rsplit(">", 2)[-2].split("<")[0]
        s.expect(row, (label in flagged) == want, f"flagged={want}? low-contrast: {flagged[:240]}")


# ---------------------------------------------------------------------------- tiers
def catalog_tiers(xpv: str) -> dict[str, str]:
    data = json.loads(subprocess.check_output([xpv, "book", "--format", "json"], text=True))
    q_tier = {r["id"]: r["tier"] for r in data["rules"]}
    tiers = {}
    for f in data["findings"]:
        question_tiers = [q_tier[q] for q in f["questions"]]
        tiers[f["id"]] = max(question_tiers, key=TIER_RANK.__getitem__)
    return tiers


SOURCE = (
    "fig.add_annotation(text='Source: fixture', showarrow=False, x=0, y=-0.2,"
    " xref='paper', yref='paper')\n"
)
TITLES = "fig.update_layout(title='T', xaxis_title='x', yaxis_title='y')\n"
# (row, file, source, rule, expected count) rendered. Oracles: Cleveland (1994), "From 3
# to 10 tick marks are generally sufficient"; Tufte (2001) Lie Factor 0.95 to 1.05.


def cramped_row(i: int) -> str:
    return (
        f"<tr><td style='padding:0'>{2000 + i}</td><td style='padding:0;text-align:right'>"
        f"{100 + i}</td></tr>"
    )


TIER_FILES = {
    "log_bar.py": (
        "import plotly.express as px\nfig = px.bar(x=['a', 'b'], y=[1, 1000], log_y=True)\n"
    ),
    "scatter3d.py": "import plotly.graph_objects as go\n"
    "fig = go.Figure(go.Scatter3d(x=[1, 2], y=[1, 2], z=[1, 2]))\n",
    "no_source.py": "import plotly.express as px\nfig = px.line(x=[1, 2, 3], y=[3, 1, 2])\n",
    "rotated.py": "import plotly.express as px\n"
    "fig = px.bar(x=['Northern region', 'Southern region', 'Eastern region'], y=[3, 4, 5])\n"
    "fig.update_xaxes(tickangle=-90)\n",
    "cramped.html": "<!doctype html><html><body><table style='border-collapse:collapse'>"
    "<caption>Revenue by year</caption><thead><tr><th>Year</th><th>Revenue</th></tr></thead><tbody>"
    + "".join(map(cramped_row, range(6)))
    + "</tbody></table><p>Source: fixture.</p></body></html>",
    "ticks12.py": "import plotly.express as px\nfig = px.scatter(x=[0, 11], y=[0, 11])\n"
    "fig.update_xaxes(dtick=1)\nfig.update_yaxes(dtick=5)\n" + TITLES + SOURCE,
    "ticks8.py": "import plotly.express as px\nfig = px.scatter(x=[0, 7], y=[0, 7])\n"
    "fig.update_xaxes(dtick=1)\nfig.update_yaxes(dtick=5)\n" + TITLES + SOURCE,
    "ticks40.py": "import plotly.express as px\nfig = px.scatter(x=[0, 39], y=[0, 39])\n"
    "fig.update_xaxes(dtick=1)\nfig.update_yaxes(dtick=5)\n" + TITLES + SOURCE,
    "bubble_diameter.py": "import plotly.graph_objects as go\nfig = go.Figure(go.Scatter("
    "x=[1, 2, 3, 4, 5, 6], y=[5, 1, 4, 2, 6, 3], mode='markers',"
    " marker={'size': [10, 20, 30, 40, 50, 60], 'sizemode': 'diameter'}))\n" + TITLES + SOURCE,
    "tiny.html": (
        "<!doctype html><html><body><figure><svg width='400' height='200'>"
        "<rect x='40' y='60' width='40' height='110' fill='#0072B2'/>"
        "<rect x='100' y='90' width='40' height='80' fill='#0072B2'/>"
        "<rect x='160' y='40' width='40' height='130' fill='#0072B2'/>"
        "<text x='40' y='190' font-size='7'>tiny tick label</text></svg>"
        "<figcaption>Source: fixture.</figcaption></figure></body></html>"
    ),
    "mpl_bubble.py": (
        "import matplotlib.pyplot as plt\nz = [10, 40, 90, 160, 250, 360]\n"
        "fig, ax = plt.subplots()\nax.scatter([1, 2, 3, 4, 5, 6], [v**0.5 for v in z], s=z)\n"
        "ax.set_title('T')\nax.set_xlabel('x')\nfig.text(0.01, 0.01, 'Source: fixture')\n"
    ),
    "bubble_area.py": "import plotly.graph_objects as go\nfig = go.Figure(go.Scatter("
    "x=[1, 2, 3, 4, 5, 6], y=[5, 1, 4, 2, 6, 3], mode='markers',"
    " marker={'size': [10, 20, 30, 40, 50, 60], 'sizemode': 'area', 'sizeref': 0.02}))\n"
    + TITLES
    + SOURCE,
}
TIER_COUNT_ROWS = [
    # Library-default time axes reach 11-23 ticks on clean lab and docs charts (lab run
    # 20261213T220340), so the count bound stays at 30 and Cleveland's 10 is guidance.
    ("12 labeled x ticks stay under the 30-tick bound", "ticks12.py", "excess-ticks", 0),
    ("8 labeled ticks stay within Cleveland's 10", "ticks8.py", "excess-ticks", 0),
    ("40 labeled x ticks exceed the 30-tick bound", "ticks40.py", "excess-ticks", 1),
    ("diameter-scaled bubbles (Lie Factor 2)", "bubble_diameter.py", "distorted-size", 1),
    ("area-scaled bubbles (Lie Factor 1)", "bubble_area.py", "distorted-size", 0),
    ("area-true matplotlib bubbles whose y tracks size", "mpl_bubble.py", "distorted-size", 0),
]


# (rule, threshold the predicate uses, stale number the fix text used to claim)
FIX_TEXT_ROWS = [("tiny-axis-labels", "9px", "11px"), ("table-cramped-cells", "4px", "6px")]
# (finding, catalog questions, finding cite quote). Oracle: the question text must describe
# what the predicate measures; Cleveland (1994) p.39 for the tick bound.
MAPPING_ROWS = [
    ("excess-ticks", ["data-ink"], "From 3 to 10 tick marks are generally sufficient"),
    ("wasted-whitespace", ["many-numbers"], ""),
]


def tier_defects(s: Section, files: dict[str, pathlib.Path]) -> list[dict]:
    defects = []
    for path in files.values():
        modes = (["--static-only"], []) if path.suffix == ".py" else ([],)
        for mode in modes:
            run = look(s.xpv, path, *mode, "--format", "json")
            defects.extend(run.report.get("defects", []))
    return defects


def section_tiers(s: Section) -> None:
    want = catalog_tiers(s.xpv)
    files = {name: s.write(name, text) for name, text in TIER_FILES.items()}
    defects = tier_defects(s, files)
    seen: defaultdict[str, set[str]] = defaultdict(set)
    for d in defects:
        seen[d["rule_id"]].add(d["tier"])
    for rule, tiers in sorted(seen.items()):
        s.expect(
            f"{rule} reported at its catalog tier",
            tiers == {want[rule]},
            f"reported {sorted(tiers)}, catalog {want[rule]}",
        )
    seen_rules = sorted(seen)
    for rule in (
        "log-scale-bars",
        "extra-dimensions",
        "missing-source",
        "table-cramped-cells",
        "rotated-ticks",
    ):
        s.expect(f"{rule} fixture fired", rule in seen, seen_rules)
    fixes = {d["rule_id"]: d["fix"] for d in defects}
    for rule, number, stale in FIX_TEXT_ROWS:
        fix = fixes.get(rule, "")
        s.expect(
            f"{rule} fix text names its {number} threshold",
            number in fix and stale not in fix,
            fix or "rule did not fire",
        )
    data = json.loads(subprocess.check_output([s.xpv, "book", "--format", "json"], text=True))
    findings = {f["id"]: f for f in data["findings"]}
    for rule, questions, quote in MAPPING_ROWS:
        f = findings[rule]
        s.expect(f"{rule} maps to {questions}", f["questions"] == questions, f["questions"])
        if quote:
            s.expect(
                f"{rule} cites the book passage",
                (f.get("cite") or {}).get("quote") == quote,
                f.get("cite"),
            )
    for row, name, rule, n in TIER_COUNT_ROWS:
        run = look(s.xpv, files[name], "--format", "json")
        got = count(run, rule)
        s.expect(row, got == n, f"{rule}: got {got}, want {n}; {run.report.get('defects')}")


# ------------------------------------------------------------------------- starters
STARTERS = [("py", "plotly", "py"), ("py", "altair", "py"), ("py", "great-tables", "py")]


def section_starters(s: Section) -> None:
    for lang, lib, ext in STARTERS:
        path = s.tmp / f"{lib}.{ext}"
        subprocess.run(
            [s.xpv, "init", "--lang", lang, "--lib", lib, "--out", str(path)],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        run = look(s.xpv, path, "--format", "json")
        summary = run.report.get("summary", {})
        s.expect(
            f"{lang}/{lib} starter is clean when rendered",
            run.rc == 0 and summary.get("total") == 0 and summary.get("applied", 0) > 0,
            (run.rc, run.stderr[-200:], run.report.get("defects")),
        )


# ------------------------------------------------------------------------ checklist
def section_checklist(s: Section) -> None:
    data = json.loads(subprocess.check_output([s.xpv, "book", "--format", "json"], text=True))
    judged = [r for r in data["rules"] if r["mode"] in ("judgment", "hybrid")]
    page = s.write(
        "two.html",
        "<!doctype html><html><body>"
        + "<figure><svg width='300' height='200'><rect x='10' y='10' width='50' "
        "height='100' fill='#0072B2'/></svg></figure>" * 2 + "</body></html>",
    )
    rows = [
        (
            "chart checklist covers every wrong-tier charts question",
            "clean_line.py",
            ["--static-only"],
            {"charts"},
        ),
        ("multi-figure page adds wrong-tier views questions", "two.html", [], {"charts", "views"}),
    ]
    clean = s.write("clean_line.py", GATE_FILES["clean_line.py"])
    for row, name, args, workflows in rows:
        target = clean if name == "clean_line.py" else page
        run = look(s.xpv, target, *args, "--checklist", "--format", "json")
        items = run.report.get("checklist") or []
        ids = [i["id"] for i in items]
        wanted = set()
        for r in judged:
            if r["tier"] == "wrong" and set(r["workflows"]) & workflows:
                wanted.add(r["id"])
        s.expect(row, wanted <= set(ids), sorted(wanted - set(ids)))
        ranks = [TIER_RANK[i["tier"]] for i in items]
        s.expect(f"{row}: sorted wrong first", ranks == sorted(ranks, reverse=True), ranks)


SECTIONS = {
    "gate": section_gate,
    "ast": section_ast,
    "color": section_color,
    "tiers": section_tiers,
    "starters": section_starters,
    "checklist": section_checklist,
}


def main() -> int:
    xpv = os.environ.get("XPV_BIN") or str(
        pathlib.Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug" / "xpv"
    )
    names = sys.argv[1:] or list(SECTIONS)
    unknown = [n for n in names if n not in SECTIONS]
    if unknown:
        print(f"unknown section(s): {unknown}; choose from {list(SECTIONS)}", file=sys.stderr)
        return 2
    failed = False
    for name in names:
        with tempfile.TemporaryDirectory() as tmp:
            section = Section(name, pathlib.Path(tmp), xpv)
            SECTIONS[name](section)
        for line in section.failures:
            print(line)
        print(f"{name}: {section.rows - len(section.failures)}/{section.rows} rows pass")
        failed |= bool(section.failures)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
