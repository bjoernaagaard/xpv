import { site } from '@/lib/site';
import { renderOgImage } from '@/shell/og-image';

export const dynamic = 'force-static';

export function GET() {
  return renderOgImage({
    name: site.name,
    domain: site.domain,
    accent: site.accentDark,
    title: 'Visual 19-Book Inspector',
    description: site.tagline,
  });
}
