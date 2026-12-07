import { satteri } from '@astrojs/markdown-satteri';
import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';

const REPO_URL = 'https://git.cafe/dynd/xpv';
const siteUrl = new URL(process.env.XPV_DOCS_URL ?? 'https://xpv-docs.aagaardbs.workers.dev/');

export default defineConfig({
  site: siteUrl.origin,
  base: siteUrl.pathname,
  output: 'static',
  outDir: '../site',
  markdown: {
    processor: satteri({
      features: { smartPunctuation: false },
    }),
  },
  integrations: [
    starlight({
      title: 'xpv',
      description: 'Stateless, visual-first 19-book chart, table, and view inspector for Python, TypeScript, and coding agents.',
      social: [{ icon: 'external', label: 'GitCafe', href: REPO_URL }],
      editLink: { baseUrl: `${REPO_URL}/blob/main/website/` },
      sidebar: [
        { label: 'Get started', link: '/' },
        { label: 'Commands', slug: 'commands' },
        { label: '19-Book Catalog', slug: 'catalog' },
        { label: 'MCP Server', slug: 'mcp' },
      ],
      pagefind: true,
    }),
  ],
});
