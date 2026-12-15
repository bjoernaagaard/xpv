//! Stateless, idiomatic 19-book-compliant chart and table starters for Python and TypeScript.

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, bail};

use crate::target_io::ensure_parent_dir;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Starter {
    pub(crate) lang: &'static str,
    pub(crate) lib: &'static str,
    pub(crate) summary: &'static str,
    pub(crate) body: &'static str,
}

const STARTERS: &[Starter] = &[
    Starter {
        lang: "ts",
        lib: "recharts",
        summary: "Warm Editorial horizontal bar chart (zero baseline, Okabe-Ito, figcaption source)",
        body: r##"import { Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";

const DATA = [
  { segment: "Enterprise", revenueM: 42.8 },
  { segment: "Mid-Market", revenueM: 29.4 },
  { segment: "SMB", revenueM: 18.1 },
];

export function RevenueBySegmentChart() {
  return (
    <figure style={{ margin: 0, padding: 16, background: "#ffffff", color: "#1f2328" }}>
      <h2 style={{ margin: "0 0 4px", fontSize: 18 }}>Annual revenue by segment ($M)</h2>
      <p style={{ margin: "0 0 12px", fontSize: 13, color: "#57606a" }}>
        Sorted descending from a zero baseline
      </p>
      <div style={{ width: "100%", height: 280 }}>
        <ResponsiveContainer>
          <BarChart data={DATA} layout="vertical" margin={{ top: 8, right: 24, bottom: 8, left: 24 }}>
            <CartesianGrid horizontal={false} stroke="#e5e7eb" />
            <XAxis type="number" domain={[0, "auto"]} tick={{ fontSize: 12, fill: "#374151" }} />
            <YAxis type="category" dataKey="segment" width={100} tick={{ fontSize: 12, fill: "#111827" }} />
            <Tooltip />
            <Bar dataKey="revenueM" fill="#0072B2" radius={[0, 3, 3, 0]} />
          </BarChart>
        </ResponsiveContainer>
      </div>
      <figcaption style={{ marginTop: 8, fontSize: 12, color: "#57606a" }}>
        Source: Internal finance ledger, FY 2026 (USD millions).
      </figcaption>
    </figure>
  );
}
"##,
    },
    Starter {
        lang: "ts",
        lib: "observable-plot",
        summary: "Observable Plot sorted bar chart with explicit zero baseline and source caption",
        body: r##"import * as Plot from "@observablehq/plot";

export interface MetricRow {
  category: string;
  value: number;
}

export function renderCategoryBar(data: MetricRow[]) {
  return Plot.plot({
    width: 720,
    height: 360,
    marginLeft: 120,
    x: { label: "Value (USD millions)", domain: [0, Math.max(0, ...data.map((d) => d.value)) * 1.1], grid: true },
    y: { label: null },
    caption: "Source: Internal benchmark dataset, FY 2026.",
    marks: [
      Plot.barX(data, { y: "category", x: "value", sort: { y: "-x" }, fill: "#0072B2" }),
      Plot.ruleX([0], { stroke: "#111827" }),
    ],
  });
}
"##,
    },
    Starter {
        lang: "ts",
        lib: "echarts",
        summary: "ECharts clean multi-series line chart with Okabe-Ito palette and source note",
        body: r##"import * as echarts from "echarts";

export function mountTrendChart(container: HTMLElement) {
  const chart = echarts.init(container);
  chart.setOption({
    color: ["#0072B2", "#D55E00", "#009E73"],
    title: { text: "Quarterly throughput", subtext: "Source: Operations telemetry, FY 2026" },
    tooltip: { trigger: "axis" },
    grid: { left: 56, right: 24, top: 64, bottom: 40 },
    xAxis: { type: "category", data: ["Q1", "Q2", "Q3", "Q4"] },
    yAxis: { type: "value", min: 0, splitLine: { lineStyle: { color: "#e5e7eb" } } },
    series: [
      { name: "Actual", type: "line", data: [120, 148, 162, 189], lineStyle: { width: 2.5 } },
      { name: "Target", type: "line", data: [115, 135, 155, 175], lineStyle: { width: 2, type: "dashed" } },
    ],
  });
  return chart;
}
"##,
    },
    Starter {
        lang: "ts",
        lib: "uplot",
        summary: "uPlot time-series chart with Okabe-Ito palette, single-direction grid, and source caption",
        body: r##"import uPlot from "uplot";

export function mountForecastChart(container: HTMLElement, data: uPlot.AlignedData) {
  const plot = new uPlot(
    {
      title: "Day-ahead load forecast vs actual (GW)",
      width: Math.max(container.clientWidth, 640),
      height: 320,
      scales: {
        x: { time: true },
        y: { range: (_u, _min, max) => [0, Math.ceil(max * 1.1)] },
      },
      axes: [
        { label: "Time (UTC)", stroke: "#374151", grid: { show: false } },
        { label: "Load (GW)", size: 64, stroke: "#374151", grid: { stroke: "#e5e7eb", width: 1 } },
      ],
      series: [
        { label: "UTC" },
        { label: "Actual", stroke: "#0072B2", width: 2.5, points: { show: false } },
        { label: "Forecast", stroke: "#D55E00", width: 2, dash: [6, 4], points: { show: false } },
      ],
      legend: { show: true },
    },
    data,
    container,
  );
  const caption = document.createElement("p");
  caption.textContent = "Source: System operator telemetry, FY 2026 (GW).";
  container.appendChild(caption);
  return plot;
}
"##,
    },
    Starter {
        lang: "ts",
        lib: "plotly",
        summary: "Plotly TypeScript horizontal bar chart with zero baseline, Okabe-Ito fill, and source note",
        body: r##"import Plotly from "plotly.js-dist-min";

export interface SegmentRow {
  segment: string;
  revenueM: number;
}

export function mountSegmentBar(container: HTMLElement, rows: SegmentRow[]) {
  const sorted = [...rows].sort((a, b) => a.revenueM - b.revenueM);
  const traces = [
    {
      type: "bar",
      orientation: "h",
      x: sorted.map((r) => r.revenueM),
      y: sorted.map((r) => r.segment),
      marker: { color: "#0072B2" },
    },
  ];
  const layout = {
    title: { text: "Annual revenue by segment ($M)" },
    margin: { l: 110, r: 24, t: 56, b: 56 },
    plot_bgcolor: "#ffffff",
    paper_bgcolor: "#ffffff",
    xaxis: { title: { text: "Revenue ($M)" }, rangemode: "tozero", showgrid: true, gridcolor: "#e5e7eb" },
    yaxis: { title: { text: "" }, showgrid: false },
    annotations: [
      {
        text: "Source: Internal finance ledger, FY 2026.",
        xref: "paper",
        yref: "paper",
        x: 0,
        y: -0.2,
        showarrow: false,
        font: { size: 11, color: "#57606a" },
      },
    ],
  };
  return Plotly.newPlot(container, traces, layout, { displayModeBar: false, responsive: true });
}
"##,
    },
    Starter {
        lang: "ts",
        lib: "tanstack-table",
        summary: "TanStack Table with right-aligned tabular numerals, zero vertical rules, and source note",
        body: r##"import { flexRender, getCoreRowModel, useReactTable, type ColumnDef } from "@tanstack/react-table";

interface RegionRow {
  region: string;
  revenueM: number;
  growthPct: number;
}

const COLUMNS: ColumnDef<RegionRow>[] = [
  { accessorKey: "region", header: "Region" },
  { accessorKey: "revenueM", header: "Revenue ($M)" },
  { accessorKey: "growthPct", header: "YoY Growth (%)" },
];

export function RegionalRevenueTable({ data }: { data: RegionRow[] }) {
  const table = useReactTable({ data, columns: COLUMNS, getCoreRowModel: getCoreRowModel() });
  return (
    <figure style={{ margin: 0, background: "#ffffff", color: "#111827" }}>
      <table style={{ width: "100%", borderCollapse: "collapse", fontVariantNumeric: "tabular-nums" }}>
        <thead>
          {table.getHeaderGroups().map((hg) => (
            <tr key={hg.id} style={{ borderBottom: "2px solid #111827" }}>
              {hg.headers.map((h, idx) => (
                <th key={h.id} style={{ padding: "8px 12px", textAlign: idx === 0 ? "left" : "right" }}>
                  {flexRender(h.column.columnDef.header, h.getContext())}
                </th>
              ))}
            </tr>
          ))}
        </thead>
        <tbody>
          {table.getRowModel().rows.map((row) => (
            <tr key={row.id} style={{ borderBottom: "1px solid #e5e7eb" }}>
              {row.getVisibleCells().map((cell, idx) => (
                <td key={cell.id} style={{ padding: "8px 12px", textAlign: idx === 0 ? "left" : "right" }}>
                  {flexRender(cell.column.columnDef.cell, cell.getContext())}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
      <figcaption style={{ marginTop: 8, fontSize: 12, color: "#57606a" }}>
        Source: Consolidated regional accounts, FY 2026.
      </figcaption>
    </figure>
  );
}
"##,
    },
    Starter {
        lang: "ts",
        lib: "ag-grid",
        summary: "AG Grid starter with clean horizontal rules, right-aligned numbers, and figcaption source",
        body: r##"import { AgGridReact } from "ag-grid-react";
import type { ColDef } from "ag-grid-community";

interface MetricRow {
  region: string;
  revenueM: number;
}

const COL_DEFS: ColDef<MetricRow>[] = [
  { field: "region", headerName: "Region", flex: 1 },
  {
    field: "revenueM",
    headerName: "Revenue ($M)",
    type: "rightAligned",
    valueFormatter: (p) => (p.value == null ? "—" : Number(p.value).toFixed(1)),
  },
];

export function RevenueGrid({ rows }: { rows: MetricRow[] }) {
  return (
    <figure style={{ margin: 0 }}>
      <div style={{ width: "100%", height: 320 }}>
        <AgGridReact rowData={rows} columnDefs={COL_DEFS} suppressCellFocus />
      </div>
      <figcaption style={{ marginTop: 8, fontSize: 12, color: "#57606a" }}>
        Source: Quarterly reporting table, FY 2026.
      </figcaption>
    </figure>
  );
}
"##,
    },
    Starter {
        lang: "py",
        lib: "plotly",
        summary: "Plotly Warm Editorial bar chart with zero baseline, Okabe-Ito color, and source note",
        body: r##"import plotly.express as px

data = [
    {"segment": "Enterprise", "revenue_m": 42.8},
    {"segment": "Mid-Market", "revenue_m": 29.4},
    {"segment": "SMB", "revenue_m": 18.1},
    {"segment": "Public sector", "revenue_m": 12.6},
    {"segment": "Partners", "revenue_m": 7.3},
]

fig = px.bar(
    data,
    x="revenue_m",
    y="segment",
    orientation="h",
    title="Annual revenue by segment ($M)",
    labels={"revenue_m": "Revenue ($M)", "segment": ""},
    color_discrete_sequence=["#0072B2"],
)
fig.update_layout(
    template="simple_white",
    margin={"l": 110, "r": 24, "t": 80, "b": 96},
    yaxis={"categoryorder": "total ascending"},
)
fig.update_xaxes(rangemode="tozero", showgrid=True, gridcolor="#e5e7eb")
fig.add_annotation(
    text="Source: Internal finance ledger, FY 2026.",
    xref="paper",
    yref="paper",
    x=0,
    y=0,
    xanchor="left",
    yanchor="top",
    yshift=-60,
    showarrow=False,
    font={"size": 11, "color": "#57606a"},
)
fig.add_annotation(
    text="Segment",
    xref="paper",
    yref="paper",
    x=0,
    y=1.02,
    xanchor="right",
    yanchor="bottom",
    showarrow=False,
    font={"size": 12, "color": "#333333"},
)
"##,
    },
    Starter {
        lang: "py",
        lib: "altair",
        summary: "Altair sorted horizontal bar chart with explicit zero baseline and source caption",
        body: r##"import altair as alt
import pandas as pd

df = pd.DataFrame(
    [
        {"segment": "Enterprise", "revenue_m": 42.8},
        {"segment": "Mid-Market", "revenue_m": 29.4},
        {"segment": "SMB", "revenue_m": 18.1},
        {"segment": "Public sector", "revenue_m": 12.6},
        {"segment": "Partners", "revenue_m": 7.3},
    ]
)

chart = (
    alt.Chart(df)
    .mark_bar(color="#0072B2")
    .encode(
        x=alt.X("revenue_m:Q", title="Revenue ($M)", scale=alt.Scale(zero=True)),
        y=alt.Y(
            "segment:N",
            sort="-x",
            title="Segment",
            axis=alt.Axis(titleAngle=0, titleAlign="right", titleX=0, titleY=-8),
        ),
    )
    .properties(
        width=560,
        height=240,
        title=alt.TitleParams(
            "Annual revenue by segment ($M)",
            subtitle="Source: Internal finance ledger, FY 2026.",
        ),
    )
    .configure_view(strokeWidth=0)
)
"##,
    },
    Starter {
        lang: "py",
        lib: "great-tables",
        summary: "Great Tables clean publication table with right-aligned numbers and source note",
        body: r#"import pandas as pd
from great_tables import GT

df = pd.DataFrame(
    [
        {"Region": "North America", "Revenue ($M)": 42.8, "YoY Growth": 0.142},
        {"Region": "Europe", "Revenue ($M)": 29.4, "YoY Growth": 0.098},
        {"Region": "Asia-Pacific", "Revenue ($M)": 18.1, "YoY Growth": 0.215},
    ]
)

table = (
    GT(df)
    .tab_header(title="Regional revenue summary", subtitle="FY 2026 consolidated actuals")
    .fmt_number(columns=["Revenue ($M)"], decimals=1)
    .fmt_percent(columns=["YoY Growth"], decimals=1)
    .cols_align(align="right", columns=["Revenue ($M)", "YoY Growth"])
    .tab_source_note("Source: Consolidated regional accounts, FY 2026.")
)
"#,
    },
];

/// Returns all bundled 19-book starter definitions.
pub(crate) const fn bundled_starters() -> &'static [Starter] {
    STARTERS
}

/// Resolves one starter by required language (`py` or `ts`) and library slug.
pub(crate) fn lookup_starter(lang: &str, lib: &str) -> Result<&'static Starter> {
    STARTERS
        .iter()
        .find(|s| s.lang.eq_ignore_ascii_case(lang) && s.lib.eq_ignore_ascii_case(lib))
        .ok_or_else(|| {
            let names: Vec<String> = STARTERS
                .iter()
                .map(|s| format!("{}/{}", s.lang, s.lib))
                .collect();
            anyhow::anyhow!(
                "xpv init unsupported starter '{lang}/{lib}'. Available: {}",
                names.join(", ")
            )
        })
}

/// Resolves one starter by optional language (`py` or `ts`) and library slug.
pub(crate) fn find_starter(lang: Option<&str>, lib: Option<&str>) -> Result<&'static Starter> {
    let Some(lang) = lang else {
        bail!("xpv init missing language (`py` or `ts`).");
    };
    let Some(lib) = lib else {
        bail!("xpv init missing library name.");
    };
    lookup_starter(lang, lib)
}

/// Writes `starter` to `path`, creating parent directories when needed.
pub(crate) fn write_starter_file(starter: &Starter, path: &Path) -> Result<()> {
    ensure_parent_dir(path)?;
    fs::write(path, starter.body)
        .with_context(|| format!("xpv init failed to write starter {}", path.display()))
}
