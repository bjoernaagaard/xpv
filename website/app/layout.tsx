import { RootProvider } from 'fumadocs-ui/provider/next';
import type { Metadata } from 'next';
import type { ReactNode } from 'react';
import { site } from '@/lib/site';
import '@/shell/global.css';
import './accent.css';

export const metadata: Metadata = {
  metadataBase: new URL(site.origin),
  title: {
    default: `${site.name} — Visual 19-Book Inspector`,
    template: `%s | ${site.name}`,
  },
  description: site.tagline,
  openGraph: {
    title: site.name,
    description: site.tagline,
    url: site.origin,
    siteName: site.name,
    images: ['/og.png'],
  },
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" suppressHydrationWarning>
      <body className="flex min-h-screen flex-col">
        <a className="docs-skip" href="#nd-page">
          Skip to content
        </a>
        <RootProvider
          search={{
            options: { api: '/api/search', type: 'static' },
          }}
        >
          {children}
        </RootProvider>
      </body>
    </html>
  );
}
