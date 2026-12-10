import { site } from '@/lib/site';
import { source } from '@/lib/source';
import { renderLlmsPage } from '@/shell/llms';

export const dynamic = 'force-static';

export async function GET() {
  const blocks = await Promise.all(
    source.getPages().map(async (page) => {
      const processedMarkdown = await page.data.getText('processed');
      return renderLlmsPage(site.origin, {
        title: page.data.title,
        url: page.url,
        processedMarkdown,
      });
    }),
  );
  return new Response(blocks.join('\n---\n\n'), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
}
