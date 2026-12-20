# /// script
# requires-python = ">=3.13"
# dependencies = [
#   "plotly>=6", "altair>=5", "vl-convert-python>=1.6",
#   "great-tables>=0.17", "pandas>=2", "matplotlib>=3.9",
# ]
# ///
# Gap: falsifies xpv v2 ruleset fidelity against live Python viz libraries and rendered Chrome DOM.
# Upstream: https://docs.pytest.org/
"""Falsify xpv's v2 ruleset enforcement fidelity with named boundary tables.

Each section is one table of real `xpv look` runs whose expected outcome comes from an
external oracle: a CLI exit code, a WCAG 2.1 contrast ratio, the rendered DOM result for
the same file, or the embedded catalog served by `xpv rules`.

Usage: uv run --script scripts/fidelity.py [SECTION ...]
Sections: gate, ast, color, probes, tiers, starters, checklist (default: all).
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
from functools import cache

SEVERITY_RANK = {"style": 0, "warning": 1, "error": 2}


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
    if "json" in args:
        if proc.returncode != 0:
            message = f"{target.name} {args} exited {proc.returncode}: {proc.stderr[-500:]}"
            raise AssertionError(message)
        report = json.loads(proc.stdout)
        if not isinstance(report.get("defects"), list):
            message = f"{target.name} produced no defects array"
            raise AssertionError(message)
    return Run(proc.returncode, proc.stdout, proc.stderr, report)


def count(run: Run, rule: str) -> int:
    return sum(d["rule_id"] == rule for d in run.report["defects"])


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
        "error defect fails --fail-on error",
        "bad_bar.py",
        ["--static-only", "--fail-on", "error"],
        1,
        "gate failed",
    ),
    (
        "style defect passes --fail-on warning",
        "ugly_table.tsx",
        ["--static-only", "--fail-on", "warning"],
        0,
        "",
    ),
    (
        "style defect fails --fail-on style",
        "ugly_table.tsx",
        ["--static-only", "--fail-on", "style"],
        1,
        "gate failed",
    ),
    (
        "non-visual file is not evaluated",
        "util.py",
        ["--static-only", "--fail-on", "error"],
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
        "non-zero-baseline" in applied and clean.report.get("summary", {}).get("total") == 0,
        (applied, clean.report.get("defects")),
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
    run = look(s.xpv, tsx, "--fail-on", "style")
    s.expect(
        "rendered tsx placeholder is not evaluated",
        run.rc == 1 and "not evaluated" in run.stdout + run.stderr,
        (run.rc, run.stdout[-200:]),
    )


# ------------------------------------------------------------------------------ ast
# (row, file, source, rule, expected count) under --static-only.
# Oracle: the rendered DOM verdict for the same chart.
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
        "echarts setOption dual yAxis",
        "echarts_dual.tsx",
        (
            "import * as echarts from 'echarts/core';\n"
            "export function Chart(el: HTMLDivElement) {\n"
            "  const c = echarts.init(el);\n"
            "  c.setOption({\n"
            "    yAxis: [{ type: 'value' }, { type: 'value' }],\n"
            "    series: [{ type: 'line' }],\n"
            "  });\n"
            "}\n"
        ),
        "dual-axis",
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
    runs: dict[str, Run] = {}
    for row, name, source, rule, want in AST_ROWS:
        if source is not None:
            runs[name] = look(s.xpv, s.write(name, source), "--static-only", "--format", "json")
        run = runs[name]
        got = count(run, rule)
        s.expect(row, got == want, f"{rule}: got {got}, want {want}; {run.report.get('defects')}")


# ---------------------------------------------------------------------------- color
# (row, label, svg text element, flagged?) Oracle: WCAG 2.1 SC 1.4.3 ratio of the composited
# text colour against the pixels behind it; large scale = 24px, or 18.66px when bold.
COLOR_ROWS = [
    (
        "20% alpha black (1.61:1)",
        "alpha twenty label",
        '<text x="20" y="30" font-size="14" fill="rgba(0,0,0,0.2)">{label}</text>',
        True,
    ),
    (
        "oklch light grey (about 1.2:1)",
        "oklch grey label",
        '<text x="20" y="60" font-size="14" style="fill: oklch(0.93 0 0)">{label}</text>',
        True,
    ),
    (
        "4-digit hex alpha",
        "short hex label",
        '<text x="20" y="90" font-size="14" fill="#0003">{label}</text>',
        True,
    ),
    (
        "fill-opacity 0.25 black",
        "fill opacity label",
        ('<text x="20" y="120" font-size="14" fill="#000" fill-opacity="0.25">{label}</text>'),
        True,
    ),
    (
        "20px regular #949494 (3.03:1)",
        "twenty regular label",
        '<text x="20" y="150" font-size="20" fill="#949494">{label}</text>',
        True,
    ),
    (
        "20px bold #949494 (3.03:1, large)",
        "twenty bold label",
        ('<text x="20" y="180" font-size="20" font-weight="700" fill="#949494">{label}</text>'),
        False,
    ),
    (
        "24px regular #949494 (3.03:1, large)",
        "twenty four label",
        '<text x="20" y="210" font-size="24" fill="#949494">{label}</text>',
        False,
    ),
    (
        "light grey control (1.32:1)",
        "control grey label",
        '<text x="20" y="240" font-size="14" fill="#e0e0e0">{label}</text>',
        True,
    ),
    (
        "white on blue rect (4.82:1)",
        "white on blue label",
        (
            '<rect x="300" y="250" width="260" height="40" fill="#1f77b4"/>'
            '<text x="310" y="275" font-size="14" fill="#ffffff">{label}</text>'
        ),
        False,
    ),
    (
        "dark on dark rect (1.1:1)",
        "dark on dark label",
        (
            '<rect x="300" y="200" width="260" height="40" fill="#222222"/>'
            '<text x="310" y="225" font-size="14" fill="#333333">{label}</text>'
        ),
        True,
    ),
]


def section_color(s: Section) -> None:
    body = "".join(svg.format(label=label) for _, label, svg, _ in COLOR_ROWS)
    page = s.write(
        "colors.html",
        "<!doctype html><html><body style='background:#fff'><figure>"
        f"<svg width='600' height='300' viewBox='0 0 600 300'>{body}</svg>"
        "<figcaption>Source: fixture.</figcaption></figure></body></html>",
    )
    run = look(s.xpv, page, "--format", "json")
    defects = run.report["defects"]
    flagged = " ".join(d["measured"] for d in defects if d["rule_id"] == "low-contrast")
    measured = {item["text"] for item in run.report["dom_metrics"]["text_items"]}
    for row, label, _, want in COLOR_ROWS:
        s.expect(row, label in measured and (label in flagged) == want, (label, measured, flagged))


PROBE_PAGE = """<!doctype html><html><body>
<svg class="plot-test" width="360" height="180">
  <g aria-label="x-axis tick label"><text x="50" y="160">Q1</text>
    <text x="200" y="160">A2</text></g>
  <g aria-label="text"><text x="240" y="50">Revenue</text></g>
  <g aria-label="line"><path stroke="blue" fill="none" d="M50,120L120,70L220,50"/></g>
</svg>
<div _echarts_instance_="local"><canvas width="360" height="180"></canvas></div>
<script>
const ctx = document.querySelector("canvas").getContext("2d");
ctx.fillStyle = "#111";
ctx.fillRect(0, 0, 360, 180);
ctx.font = "14px sans-serif";
ctx.fillStyle = "#fff";
ctx.fillText("Bright heading", 40, 30);
ctx.fillStyle = "#333";
ctx.fillText("Dim heading", 40, 70);
ctx.beginPath();
for (const y of [20, 130]) { ctx.moveTo(20, y); ctx.lineTo(340, y); }
ctx.stroke();
ctx.fillStyle = "#fff";
ctx.fillText("Q1", 50, 160);
ctx.fillText("A2", 200, 160);
ctx.globalAlpha = 0;
ctx.fillText("Invisible heading", 40, 110);
</script>
<table><tbody><tr><td>First</td><td>1e999</td></tr>
<tr><td>Second</td><td>42</td></tr><tr class="gt_grand_summary_row"></tr></tbody></table>
</body></html>"""

VEGA_PAGE = """import vl_convert
print('<!doctype html><div id="vis"></div><script>', vl_convert.javascript_bundle(), '</script>')
print('''<script>
vegaEmbed("#vis", {
  width: 300, height: 150, mark: "bar",
  data: {values: [{x:"A", y:2}, {x:"B", y:3}]},
  encoding: {x:{field:"x", type:"nominal"}, y:{field:"y", type:"quantitative"}}
}, {renderer:"canvas", actions:false}).then(({view}) => {
  // Expose the bundled View class as in a UMD page before the next render.
  window.vega = {View: view.constructor};
  return view.runAsync();
});
</script>''')
"""


LAZY_IMG_SRC = (
    "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='320' height='200'%3E"
    "%3Crect width='320' height='200' fill='%230072B2'/%3E%3C/svg%3E"
)
LAZY_IMG_PAGE = (
    "<!doctype html><html><body>"
    '<div style="height:2600px">Spacer above offscreen lazy image</div>'
    f'<img loading="lazy" width="320" height="200" alt="Offscreen lazy chart" src="{LAZY_IMG_SRC}">'
    "</body></html>"
)

DARK_SCHEME_PAGE = """<!doctype html><html><head>
<meta name="color-scheme" content="light dark">
</head><body>
<p>Readable body text on default Canvas</p>
</body></html>"""

DARK_CARD_CANVAS_PAGE = """<!doctype html><html><body style="background:#111;color:#fff">
<div class="uplot"><div class="u-wrap" style="position:relative">
  <div class="u-over" style="position:absolute;left:20px;top:30px;width:320px;height:110px"></div>
  <canvas width="360" height="190"></canvas>
</div></div>
<script>
const ctx = document.querySelector("canvas").getContext("2d");
ctx.font = "14px sans-serif";
ctx.fillStyle = "#ffffff";
ctx.fillText("Light label on dark card", 40, 22);
ctx.beginPath();
ctx.moveTo(20, 30); ctx.lineTo(340, 30);
ctx.moveTo(20, 140); ctx.lineTo(340, 140);
ctx.strokeStyle = "#444";
ctx.stroke();
ctx.fillStyle = "#ffffff";
ctx.fillText("0", 30, 158);
ctx.fillText("50", 172, 158);
ctx.fillText("100", 310, 158);
ctx.fillText("Elapsed time (s)", 130, 180);
</script>
</body></html>"""

MPL_USE_SCATTER_PAGE = """<!doctype html><html><body>
<svg width="400" height="240" viewBox="0 0 400 240">
  <metadata>Matplotlib v3.9</metadata>
  <defs>
    <path id="dot" d="M -4 -4 L 4 -4 L 4 4 L -4 4 z"/>
  </defs>
  <g id="figure_1"><g id="axes_1">
    <g id="patch_1"><path d="M 40 20 L 360 20 L 360 200 L 40 200 z" style="fill: #ffffff"/></g>
    <g id="PathCollection_1">
      <use href="#dot" x="100" y="100" style="fill: #d62728; stroke: #d62728"/>
      <use href="#dot" x="180" y="80" style="fill: #d62728; stroke: #d62728"/>
    </g>
    <g id="PathCollection_2">
      <use href="#dot" x="220" y="140" style="fill: #2ca02c; stroke: #2ca02c"/>
      <use href="#dot" x="300" y="120" style="fill: #2ca02c; stroke: #2ca02c"/>
    </g>
  </g></g>
</svg>
</body></html>"""

TABLE_WITH_ICON_PAGE = """<!doctype html><html><body>
<svg style="display:none">
  <symbol id="icon-info" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></symbol>
</svg>
<svg width="16" height="16"><use href="#icon-info"/></svg>
<table><caption>Quarterly totals</caption><thead><tr><th>Quarter</th><th>Total</th></tr></thead>
<tbody><tr><td>Q1</td><td style="text-align:right">10</td></tr></tbody></table>
</body></html>"""

HORIZONTAL_ECHARTS_PAGE = """<!doctype html><html><body>
<div id="ec" _echarts_instance_="ec_h" style="width:420px;height:260px">
  <canvas width="420" height="260" style="width:420px;height:260px"></canvas>
</div>
<script>
const root = document.getElementById("ec");
const xTicks = [0, 1, 2, 3, 4].map((v) => ({ value: v }));
const cats = ["Alpha", "Beta", "Delta", "Gamma", "Omega"];
const option = {
  title: { text: "Regional Revenue" },
  xAxis: [{ type: "value" }],
  yAxis: [{ type: "category", data: cats }],
  series: [{ type: "bar", data: [12, 48, 25, 60, 19] }],
};
const model = {
  getComponent(key) {
    if (key === "xAxis") {
      const scale = {
        getExtent: () => [0, 60],
        getTicks: () => xTicks,
        getLabel: (t) => String(t.value),
      };
      return { axis: { type: "value", scale } };
    }
    if (key === "yAxis") {
      const scale = {
        getTicks: () => cats.map((_, i) => ({ value: i })),
        getLabel: (t) => cats[t.value],
      };
      return { axis: { type: "category", scale } };
    }
    return null;
  },
};
const inst = { getOption: () => option, getModel: () => model };
window.echarts = { getInstanceByDom: (el) => (el === root ? inst : null) };
</script>
</body></html>"""


def section_probes(s: Section) -> None:
    run = look(s.xpv, s.write("probes.html", PROBE_PAGE), "--format", "json")
    dom = run.report["dom_metrics"]
    facts = {f["backend"]: f["facts"] for f in dom["figures"]}
    plot = facts["observable-plot"]
    axis = plot["axes"][0]
    s.expect(
        "alphanumeric ticks are categorical",
        axis["labels"] == ["Q1", "A2"] and axis["scale"] == "band" and axis["domain"] is None,
        axis,
    )
    s.expect("text before line is a direct label", plot["direct_labels"], plot)
    table = dom["tables"][0]
    s.expect("overflow excluded from numbers", table["columns"][1]["values"] == [42], table)
    s.expect("empty summary row ignored", table["total_row"] is None, table)
    canvas = facts["echarts"]
    ticks = next(a for a in canvas["axes"] if a["dim"] == "x")
    s.expect(
        "canvas categorical ticks",
        ticks["labels"] == ["Q1", "A2"] and ticks["scale"] == "band",
        ticks,
    )
    texts = canvas["texts"]
    s.expect(
        "transparent canvas text omitted",
        {"Bright heading", "Dim heading"} <= set(texts) and "Invisible heading" not in texts,
        texts,
    )
    contrast = [d["measured"] for d in run.report["defects"] if d["rule_id"] == "low-contrast"]
    s.expect(
        "canvas contrast uses dark fill",
        len(contrast) == 1 and "Dim heading" in contrast[0],
        contrast,
    )

    vega = look(s.xpv, s.write("vega.py", VEGA_PAGE), "--format", "json").report["dom_metrics"]
    figure = next(f for f in vega["figures"] if f["backend"] == "vega")
    s.expect(
        "Vega twin measured and removed",
        figure["twin"]
        and vega["svg_count"] == 0
        and vega["view_count"] == 1
        and len(figure["facts"]["bars"]) == 2,
        (vega["svg_count"], vega["view_count"], figure),
    )

    lazy = look(s.xpv, s.write("lazy_img.html", LAZY_IMG_PAGE), "--format", "json")
    s.expect(
        "offscreen lazy img does not hang",
        lazy.rc == 0 and any(f["kind"] == "img" for f in lazy.report["dom_metrics"]["figures"]),
        lazy.report.get("dom_metrics", {}).get("figures"),
    )

    dark_scheme = look(
        s.xpv, s.write("dark_scheme.html", DARK_SCHEME_PAGE), "--theme", "dark", "--format", "json"
    )
    dark_texts = dark_scheme.report["dom_metrics"]["text_items"]
    s.expect(
        "dark-scheme default Canvas avoids false 1:1 contrast",
        count(dark_scheme, "low-contrast") == 0
        and bool(dark_texts)
        and dark_texts[0]["background"] != "rgb(255, 255, 255)",
        (dark_texts, dark_scheme.report["defects"]),
    )

    dark_card = look(s.xpv, s.write("dark_card.html", DARK_CARD_CANVAS_PAGE), "--format", "json")
    dark_figures = dark_card.report["dom_metrics"]["figures"]
    dark_fig = next(f for f in dark_figures if f["backend"] == "uplot")
    dark_x = next(a for a in dark_fig["facts"]["axes"] if a["dim"] == "x")
    s.expect(
        "dark-card canvas inherits dark background for contrast",
        count(dark_card, "low-contrast") == 0
        and dark_fig["facts"]["background"] == "rgb(17, 17, 17)",
        (dark_fig["facts"]["background"], dark_card.report["defects"]),
    )
    s.expect(
        "centered canvas x-axis title stays distinct from ticks",
        dark_x["title"] == "Elapsed time (s)" and dark_x["labels"] == ["0", "50", "100"],
        dark_x,
    )

    mpl_use = look(s.xpv, s.write("mpl_use.html", MPL_USE_SCATTER_PAGE), "--format", "json")
    palette = {c["color"] for c in mpl_use.report["dom_metrics"]["palette_colors"]}
    s.expect(
        "matplotlib <use> scatter marks populate palette_colors",
        {"rgb(214, 39, 40)", "rgb(44, 160, 44)"} <= palette,
        sorted(palette),
    )

    icon_tbl = look(
        s.xpv, s.write("icon_table.html", TABLE_WITH_ICON_PAGE), "--checklist", "--format", "json"
    )
    icon_dom = icon_tbl.report["dom_metrics"]
    s.expect(
        "hidden sprite and 16px icon do not inflate svg_count",
        icon_dom["svg_count"] == 0 and icon_dom["table_count"] == 1,
        (icon_dom["svg_count"], icon_dom["table_count"]),
    )

    horiz_ec = look(s.xpv, s.write("horiz_ec.html", HORIZONTAL_ECHARTS_PAGE), "--format", "json")
    horiz_fig = next(
        f for f in horiz_ec.report["dom_metrics"]["figures"] if f["backend"] == "echarts"
    )
    horiz_labels = [b["label"] for b in horiz_fig["facts"]["bars"]]
    s.expect(
        "horizontal ECharts bars read categorical y-axis labels",
        horiz_labels == ["Alpha", "Beta", "Delta", "Gamma", "Omega"]
        and count(horiz_ec, "alphabetical-order") == 1,
        (horiz_labels, horiz_ec.report["defects"]),
    )


# ---------------------------------------------------------------------------- tiers
@cache
def catalog(xpv: str) -> dict:
    return json.loads(subprocess.check_output([xpv, "rules", "--format", "json"], text=True))


def catalog_severities(xpv: str) -> dict[str, str]:
    data = catalog(xpv)
    return {r["id"]: r["severity"] for r in data["rules"]}


SOURCE = (
    "fig.add_annotation(text='Source: fixture', showarrow=False, x=0, y=-0.2,"
    " xref='paper', yref='paper')\n"
)
TITLES = "fig.update_layout(title='T', xaxis_title='x', yaxis_title='y')\n"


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
# (row, file, rule, expected count) rendered. Oracles: Cleveland (1994), "From 3 to 10
# tick marks are generally sufficient"; Tufte (2001) Lie Factor 0.95 to 1.05.
TIER_COUNT_ROWS = [
    ("7px axis label", "tiny.html", "tiny-axis-labels", 1),
    # Library-default time axes reach 11-23 ticks on clean lab and docs charts (lab run
    # 20261213T220340), so the count bound stays at 30 and Cleveland's 10 is guidance.
    ("12 labeled x ticks stay under the 30-tick bound", "ticks12.py", "excess-ticks", 0),
    ("8 labeled ticks stay within Cleveland's 10", "ticks8.py", "excess-ticks", 0),
    ("40 labeled x ticks exceed the 30-tick bound", "ticks40.py", "excess-ticks", 1),
    ("diameter-scaled bubbles (Lie Factor 2)", "bubble_diameter.py", "distorted-size", 1),
    ("area-scaled bubbles (Lie Factor 1)", "bubble_area.py", "distorted-size", 0),
    ("area-true matplotlib bubbles whose y tracks size", "mpl_bubble.py", "distorted-size", 0),
]


def tier_defects(s: Section) -> tuple[list[dict], dict[str, Run]]:
    defects = []
    rendered = {}
    for name, text in TIER_FILES.items():
        path = s.write(name, text)
        if path.suffix == ".py":
            static = look(s.xpv, path, "--static-only", "--format", "json")
            defects.extend(static.report["defects"])
        rendered[name] = look(s.xpv, path, "--format", "json")
        defects.extend(rendered[name].report["defects"])
    return defects, rendered


def section_tiers(s: Section) -> None:
    want = catalog_severities(s.xpv)
    defects, rendered = tier_defects(s)
    seen: defaultdict[str, set[str]] = defaultdict(set)
    for d in defects:
        seen[d["rule_id"]].add(d["severity"])
    for rule, severities in sorted(seen.items()):
        s.expect(
            f"{rule} reported at its catalog severity",
            severities == {want[rule]},
            f"reported {sorted(severities)}, catalog {want[rule]}",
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
    for row, name, rule, n in TIER_COUNT_ROWS:
        run = rendered[name]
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
            run.rc == 0
            and summary.get("evaluated") is True
            and summary.get("total") == 0
            and summary.get("applied", 0) > 0
            and not run.report.get("probe_errors"),
            (
                run.rc,
                run.stderr[-200:],
                summary,
                run.report.get("probe_errors"),
                run.report.get("defects"),
            ),
        )


# ------------------------------------------------------------------------ checklist
def section_checklist(s: Section) -> None:
    data = catalog(s.xpv)
    checklist_rules = [r for r in data["rules"] if r["mode"] in ("checklist", "hybrid")]
    page = s.write(
        "two.html",
        "<!doctype html><html><body>"
        + "<figure><svg width='300' height='200'><rect x='10' y='10' width='50' "
        "height='100' fill='#0072B2'/></svg></figure>" * 2 + "</body></html>",
    )
    rows = [
        (
            "publication checklist covers every error-severity publication rule",
            "clean_line.py",
            ["--static-only", "--profile", "publication"],
            "publication",
        ),
        (
            "multi-figure page selects dashboard checklist rules",
            "two.html",
            [],
            "dashboard",
        ),
    ]
    clean = s.write("clean_line.py", GATE_FILES["clean_line.py"])
    for row, name, args, profile in rows:
        target = clean if name == "clean_line.py" else page
        run = look(s.xpv, target, *args, "--checklist", "--format", "json")
        items = run.report.get("checklist") or []
        ids = [i["id"] for i in items]
        wanted = {
            r["id"]
            for r in checklist_rules
            if r["severity"] == "error" and profile in r["profiles"]
        }
        s.expect(row, wanted <= set(ids), sorted(wanted - set(ids)))
        ranks = [SEVERITY_RANK[i["severity"]] for i in items]
        s.expect(f"{row}: sorted error first", ranks == sorted(ranks, reverse=True), ranks)


SECTIONS = {
    "gate": section_gate,
    "ast": section_ast,
    "color": section_color,
    "probes": section_probes,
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
