import { site } from '@/lib/site';
import { source } from '@/lib/source';
import { renderLlmsPage } from '@/shell/llms';

export const dynamic = 'force-static';

export async function GET(
  _req: Request,
  ctx: { params: Promise<{ slug?: string[] }> },
) {
  const { slug = [] } = await ctx.params;
  const trimmed = slug.at(-1) === 'content.md' ? slug.slice(0, -1) : slug;
  const pageSlugs =
    trimmed.length === 1 && trimmed[0] === 'index' ? [] : trimmed;
  const page = source.getPage(pageSlugs);
  if (!page) {
    return new Response('Not Found', { status: 404 });
  }
  const processedMarkdown = await page.data.getText('processed');
  return new Response(
    renderLlmsPage(site.origin, {
      title: page.data.title,
      url: page.url,
      processedMarkdown,
    }),
    { headers: { 'Content-Type': 'text/markdown; charset=utf-8' } },
  );
}

export function generateStaticParams() {
  return source.getPages().map((page) => ({
    slug:
      page.slugs.length === 0
        ? ['index', 'content.md']
        : [...page.slugs, 'content.md'],
  }));
}
