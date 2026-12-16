'use client';

const TOOLS = [
  {
    id: 'xpd',
    name: 'xpd',
    role: 'Static Python linter and library index',
    href: 'https://xpd.dynd.ai/',
    dot: 'bg-blue-500',
  },
  {
    id: 'xpo',
    name: 'xpo',
    role: 'Durable analysis workflows and quests',
    href: 'https://xpo.dynd.ai/',
    dot: 'bg-amber-500',
  },
  {
    id: 'xpv',
    name: 'xpv',
    role: 'Visual chart, table, and dashboard inspector',
    href: 'https://xpv.dynd.ai/',
    dot: 'bg-teal-500',
  },
] as const;

export type SuiteToolId = (typeof TOOLS)[number]['id'];

export function SuiteSwitcher({ current }: { current: SuiteToolId }) {
  return (
    <div className="mb-2 rounded-xl border border-fd-border bg-fd-card p-1.5 shadow-xs">
      <div className="px-2 pb-1 text-[10px] font-semibold tracking-wider text-fd-muted-foreground uppercase">
        dynd.ai Python Suite
      </div>
      <div className="grid grid-cols-3 gap-1">
        {TOOLS.map((tool) => {
          const active = tool.id === current;
          return (
            <a
              key={tool.id}
              href={active ? '/' : tool.href}
              aria-current={active ? 'page' : undefined}
              className={
                active
                  ? 'flex items-center justify-center gap-1.5 rounded-lg bg-fd-primary px-2 py-1.5 text-xs font-semibold text-fd-primary-foreground shadow-xs transition-colors'
                  : 'flex items-center justify-center gap-1.5 rounded-lg px-2 py-1.5 text-xs font-medium text-fd-muted-foreground hover:bg-fd-accent hover:text-fd-accent-foreground transition-colors'
              }
              title={tool.role}
            >
              <span
                className={`size-1.5 rounded-full ${active ? 'bg-fd-primary-foreground' : tool.dot}`}
              />
              <span>{tool.name}</span>
            </a>
          );
        })}
      </div>
    </div>
  );
}
