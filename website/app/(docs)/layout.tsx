import { DocsLayout } from 'fumadocs-ui/layouts/docs';
import type { ReactNode } from 'react';
import { site } from '@/lib/site';
import { source } from '@/lib/source';
import { SuiteSwitcher } from '@/shell/SuiteSwitcher';

export default function Layout({ children }: { children: ReactNode }) {
  return (
    <DocsLayout
      tree={source.getPageTree()}
      nav={{
        title: (
          <span className="flex items-center gap-2 font-semibold tracking-tight">
            <span className="inline-flex size-5 items-center justify-center rounded-md bg-fd-primary text-[11px] font-bold text-fd-primary-foreground">
              xp
            </span>
            <span>{site.name}</span>
            <span className="rounded bg-fd-muted px-1.5 py-0.5 font-mono text-[10px] font-medium text-fd-muted-foreground">
              v{site.version}
            </span>
          </span>
        ),
        url: '/',
      }}
      sidebar={{
        banner: <SuiteSwitcher current={site.id} />,
      }}
      links={[
        { text: 'llms.txt', url: '/llms.txt' },
        { text: 'GitCafe', url: site.repoUrl, external: true },
      ]}
    >
      {children}
    </DocsLayout>
  );
}
