'use client';

import { useEffect, useMemo, useState } from 'react';

interface RuleEntry {
  id: string;
  severity: string;
  group: string;
  mode: string;
  profiles: string[];
  surfaces: string[];
  invariant: string;
  standards: string[];
  href: string;
}

export function RuleExplorer() {
  const [rules, setRules] = useState<RuleEntry[]>([]);
  const [severity, setSeverity] = useState('all');
  const [profile, setProfile] = useState('all');
  const [mode, setMode] = useState('all');
  const [query, setQuery] = useState('');

  useEffect(() => {
    fetch('/data/catalog-index.json')
      .then((r) => r.json())
      .then((d) => setRules(d.rules ?? []))
      .catch(() => setRules([]));
  }, []);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return rules.filter((r) => {
      if (severity !== 'all' && r.severity !== severity) return false;
      if (profile !== 'all' && !r.profiles.includes(profile)) return false;
      if (mode !== 'all' && r.mode !== mode) return false;
      if (
        q &&
        !r.id.toLowerCase().includes(q) &&
        !r.group.toLowerCase().includes(q) &&
        !r.invariant.toLowerCase().includes(q) &&
        !r.standards.join(' ').toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
  }, [rules, severity, profile, mode, query]);

  return (
    <div className="not-prose my-6 overflow-hidden rounded-xl border border-fd-border bg-fd-card">
      <div className="flex flex-wrap items-center gap-2 border-b border-fd-border bg-fd-muted/40 p-3">
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search 84 v2 rules by ID, invariant, group, or standard..."
          className="min-w-52 flex-1 rounded-lg border border-fd-border bg-fd-background px-3 py-1.5 text-xs text-fd-foreground outline-none focus:border-fd-primary"
        />
        <div className="flex flex-wrap gap-1">
          {['all', 'error', 'warning', 'style'].map((level) => (
            <button
              key={level}
              type="button"
              onClick={() => setSeverity(level)}
              className={
                severity === level
                  ? 'rounded-md bg-fd-primary px-2.5 py-1 font-mono text-xs font-semibold text-fd-primary-foreground'
                  : 'rounded-md border border-fd-border bg-fd-background px-2.5 py-1 font-mono text-xs text-fd-muted-foreground hover:text-fd-foreground'
              }
            >
              {level}
            </button>
          ))}
        </div>
        <select
          aria-label="Filter by profile"
          value={profile}
          onChange={(e) => setProfile(e.target.value)}
          className="rounded-md border border-fd-border bg-fd-background px-2 py-1 font-mono text-xs text-fd-foreground"
        >
          <option value="all">all profiles</option>
          <option value="dashboard">dashboard</option>
          <option value="publication">publication</option>
          <option value="table">table</option>
        </select>
        <select
          aria-label="Filter by mode"
          value={mode}
          onChange={(e) => setMode(e.target.value)}
          className="rounded-md border border-fd-border bg-fd-background px-2 py-1 font-mono text-xs text-fd-foreground"
        >
          <option value="all">all modes</option>
          <option value="mechanical">mechanical</option>
          <option value="hybrid">hybrid</option>
          <option value="checklist">checklist</option>
        </select>
      </div>
      <div className="border-b border-fd-border px-4 py-2 font-mono text-[11px] text-fd-muted-foreground">
        Showing {filtered.length} of {rules.length} rules
      </div>
      <div className="max-h-[460px] divide-y divide-fd-border overflow-y-auto">
        {filtered.slice(0, 100).map((rule) => (
          <a
            key={rule.id}
            href={rule.href}
            className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5 text-xs transition-colors hover:bg-fd-muted/40"
          >
            <div className="min-w-0 flex-1">
              <div className="font-mono font-semibold text-fd-foreground">{rule.id}</div>
              <div className="text-fd-muted-foreground">{rule.invariant}</div>
            </div>
            <div className="flex flex-wrap items-center gap-1.5 font-mono">
              <span
                className={
                  rule.severity === 'error'
                    ? 'rounded bg-red-500/15 px-2 py-0.5 text-[11px] text-red-700 dark:text-red-300'
                    : rule.severity === 'warning'
                      ? 'rounded bg-amber-500/15 px-2 py-0.5 text-[11px] text-amber-800 dark:text-amber-200'
                      : 'rounded bg-fd-muted px-2 py-0.5 text-[11px] text-fd-muted-foreground'
                }
              >
                {rule.severity}
              </span>
              <span className="rounded bg-fd-muted px-2 py-0.5 text-[11px] text-fd-muted-foreground">
                {rule.group}
              </span>
              <span className="rounded bg-fd-muted px-2 py-0.5 text-[11px] text-fd-muted-foreground">
                {rule.mode}
              </span>
            </div>
          </a>
        ))}
      </div>
    </div>
  );
}
