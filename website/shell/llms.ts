export interface LlmsSiteConfig {
  name: string;
  description: string;
  origin: string;
}

export interface LlmsPageSummary {
  title: string;
  description?: string;
  url: string;
  markdownUrl: string;
}

export function renderLlmsIndex(
  site: LlmsSiteConfig,
  pages: LlmsPageSummary[],
): string {
  const lines = [
    `# ${site.name}`,
    '',
    `> ${site.description}`,
    '',
    '## Documentation pages',
    '',
    ...pages.map((page) => {
      const desc = page.description ? `: ${page.description}` : '';
      return `- [${page.title}](${site.origin}${page.markdownUrl})${desc}`;
    }),
    '',
  ];
  return lines.join('\n');
}

export function renderLlmsPage(
  origin: string,
  page: { title: string; url: string; processedMarkdown: string },
): string {
  return `# ${page.title} (${origin}${page.url})\n\n${page.processedMarkdown.trim()}\n`;
}
