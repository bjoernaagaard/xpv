export const site = {
  id: 'xpv' as const,
  name: 'xpv',
  version: process.env.NEXT_PUBLIC_DOCS_VERSION,
  domain: 'xpv.dynd.ai',
  origin: (process.env.XPV_DOCS_URL ?? 'https://xpv.dynd.ai').replace(/\/$/, ''),
  tagline: 'Stateless, visual-first chart, table, and dashboard inspector for Python, TypeScript, and coding agents.',
  repoUrl: 'https://github.com/bjoernaagaard/xpv',
  branch: 'main',
  accentLight: '#0f766e',
  accentDark: '#2dd4bf',
};

export function pageMarkdownUrl(slugs: string[]): string {
  return slugs.length === 0
    ? '/llms.mdx/index/content.md'
    : `/llms.mdx/${slugs.join('/')}/content.md`;
}

export function pageSourceUrl(filePath: string, customEditUrl?: string): string {
  if (customEditUrl) return customEditUrl;
  return `${site.repoUrl}/blob/${site.branch}/website/content/docs/${filePath}`;
}
