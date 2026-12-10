'use client';

const PAIRS = [
  {
    label: 'Failing palette (Machado deuteranomaly collision)',
    status: 'FAIL',
    swatches: [
      { hex: '#d62728', name: 'Crimson', wcag: '5.1:1 AA' },
      { hex: '#2ca02c', name: 'Forest', wcag: '3.4:1 UI' },
      { hex: '#9ca3af', name: 'Muted subtitle', wcag: '2.5:1 Fail' },
    ],
  },
  {
    label: 'Passing Okabe-Ito palette (CVD-safe, AA+)',
    status: 'PASS',
    swatches: [
      { hex: '#0072B2', name: 'Okabe Blue', wcag: '5.3:1 AA' },
      { hex: '#D55E00', name: 'Vermilion', wcag: '3.9:1 UI' },
      { hex: '#475569', name: 'Slate subtitle', wcag: '7.6:1 AAA' },
    ],
  },
];

export function ColorSwatchBar() {
  return (
    <div className="not-prose my-6 grid gap-4 md:grid-cols-2">
      {PAIRS.map((pair) => (
        <div key={pair.label} className="rounded-xl border border-fd-border bg-fd-card p-4">
          <div className="mb-3 flex items-center justify-between gap-2">
            <span className="text-xs font-semibold text-fd-foreground">{pair.label}</span>
            <span
              className={
                pair.status === 'PASS'
                  ? 'rounded-full bg-emerald-500/15 px-2 py-0.5 font-mono text-[11px] font-semibold text-emerald-700 dark:text-emerald-300'
                  : 'rounded-full bg-red-500/15 px-2 py-0.5 font-mono text-[11px] font-semibold text-red-700 dark:text-red-300'
              }
            >
              {pair.status}
            </span>
          </div>
          <div className="grid grid-cols-3 gap-2">
            {pair.swatches.map((s) => (
              <div key={s.hex} className="overflow-hidden rounded-lg border border-fd-border">
                <div className="h-10 w-full" style={{ backgroundColor: s.hex }} />
                <div className="p-2 text-[11px]">
                  <div className="font-semibold text-fd-foreground">{s.name}</div>
                  <div className="font-mono text-fd-muted-foreground">{s.hex}</div>
                  <div className="font-mono text-fd-muted-foreground">{s.wcag}</div>
                </div>
              </div>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}
