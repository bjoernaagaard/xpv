import { pageMarkdownUrl, site } from '@/lib/site';
import { source } from '@/lib/source';
import { renderLlmsIndex } from '@/shell/llms';

export const dynamic = 'force-static';

export async function GET() {
  const pages = source.getPages().map((page) => ({
    title: page.data.title,
    description: page.data.description,
    url: page.url,
    markdownUrl: pageMarkdownUrl(page.slugs),
  }));
  return new Response(
    renderLlmsIndex(
      { name: site.name, description: site.tagline, origin: site.origin },
      pages,
    ),
    { headers: { 'Content-Type': 'text/plain; charset=utf-8' } },
  );
}
