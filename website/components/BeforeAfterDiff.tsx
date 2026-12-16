'use client';

import showcaseData from '@/lib/showcase-data.json';

type ShowcaseKey = keyof typeof showcaseData;

export function BeforeAfterDiff({ pair = 'bar-baseline' }: { pair?: ShowcaseKey }) {
  const item = showcaseData[pair];
  if (!item) return null;
  const pct = ((item.after.compare?.changed_pixel_ratio ?? 0) * 100).toFixed(1);
  const uniqueRules = Array.from(
    new Map(item.before.defects.map((d) => [`${d.severity}:${d.rule_id}`, d])).values(),
  );

  return (
    <div className="not-prose my-6 overflow-hidden rounded-xl border border-fd-border bg-fd-card shadow-xs">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-fd-border bg-fd-muted/40 px-4 py-2.5 text-xs">
        <span className="font-semibold text-fd-foreground">
          {item.title}{' '}
          <code className="ml-1 rounded bg-fd-muted px-1.5 py-0.5 font-mono text-[11px]">
            xpv look --compare
          </code>
        </span>
        <div className="flex flex-wrap items-center gap-2 font-mono">
          <span className="rounded-full bg-red-500/15 px-2.5 py-0.5 font-semibold text-red-700 dark:text-red-300">
            Before: {item.before.summary.total} defects
          </span>
          <span className="rounded-full bg-emerald-500/15 px-2.5 py-0.5 font-semibold text-emerald-700 dark:text-emerald-300">
            After: {item.after.summary.total} defects
          </span>
          <span className="rounded-full bg-fd-muted px-2.5 py-0.5 text-fd-muted-foreground">
            {pct}% pixels changed
          </span>
        </div>
      </div>

      <div className="grid gap-4 p-4 md:grid-cols-2">
        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between text-xs font-medium">
            <span className="text-red-700 dark:text-red-300">{item.beforeLabel}</span>
            <span className="font-mono text-fd-muted-foreground">{item.viewport}</span>
          </div>
          <div className="overflow-hidden rounded-lg border border-red-500/30 bg-white p-1">
            <img
              src={item.beforeImage}
              alt={`${item.title} before`}
              className="block w-full rounded"
            />
          </div>
          <div className="flex flex-wrap gap-1.5 pt-1">
            {uniqueRules.map((d) => (
              <span
                key={`${d.severity}:${d.rule_id}`}
                className={
                  d.severity === 'error'
                    ? 'rounded-md border border-red-500/30 bg-red-500/10 px-2 py-0.5 font-mono text-[11px] text-red-700 dark:text-red-300'
                    : d.severity === 'warning'
                      ? 'rounded-md border border-amber-500/30 bg-amber-500/10 px-2 py-0.5 font-mono text-[11px] text-amber-800 dark:text-amber-200'
                      : 'rounded-md border border-fd-border bg-fd-muted px-2 py-0.5 font-mono text-[11px] text-fd-muted-foreground'
                }
              >
                {d.severity}: {d.rule_id}
              </span>
            ))}
          </div>
        </div>

        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between text-xs font-medium">
            <span className="text-emerald-700 dark:text-emerald-300">{item.afterLabel}</span>
            <span className="font-mono text-fd-muted-foreground">0 defects</span>
          </div>
          <div className="overflow-hidden rounded-lg border border-emerald-500/30 bg-white p-1">
            <img
              src={item.afterImage}
              alt={`${item.title} after`}
              className="block w-full rounded"
            />
          </div>
          <div className="flex flex-wrap gap-1.5 pt-1">
            <span className="rounded-md border border-emerald-500/30 bg-emerald-500/10 px-2 py-0.5 font-mono text-[11px] text-emerald-800 dark:text-emerald-200">
              summary.total = 0
            </span>
            <span className="rounded-md border border-fd-border bg-fd-muted px-2 py-0.5 font-mono text-[11px] text-fd-muted-foreground">
              mean_abs_diff = {(item.after.compare?.mean_abs_diff ?? 0).toFixed(4)}
            </span>
          </div>
        </div>
      </div>
    </div>
  );
}
