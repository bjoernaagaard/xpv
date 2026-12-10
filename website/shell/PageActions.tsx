'use client';

import { MarkdownCopyButton } from 'fumadocs-ui/layouts/docs/page';
import { ExternalLink, FileText } from 'lucide-react';

export function PageActions({
  markdownUrl,
  sourceUrl,
}: {
  markdownUrl: string;
  sourceUrl?: string;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2 border-b border-fd-border pb-5 text-xs">
      <MarkdownCopyButton markdownUrl={markdownUrl} />
      <a
        href={markdownUrl}
        className="inline-flex items-center gap-1.5 rounded-lg border border-fd-border bg-fd-card px-2.5 py-1.5 font-medium text-fd-muted-foreground transition-colors hover:bg-fd-accent hover:text-fd-accent-foreground"
      >
        <FileText className="size-3.5" />
        <span>View Markdown</span>
      </a>
      {sourceUrl ? (
        <a
          href={sourceUrl}
          target="_blank"
          rel="noreferrer"
          className="inline-flex items-center gap-1.5 rounded-lg border border-fd-border bg-fd-card px-2.5 py-1.5 font-medium text-fd-muted-foreground transition-colors hover:bg-fd-accent hover:text-fd-accent-foreground"
        >
          <ExternalLink className="size-3.5" />
          <span>Open in GitCafe</span>
        </a>
      ) : null}
    </div>
  );
}
