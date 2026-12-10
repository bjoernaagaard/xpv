import { ImageResponse } from 'next/og';

export function renderOgImage(opts: {
  name: string;
  domain: string;
  accent: string;
  title: string;
  description: string;
}) {
  return new ImageResponse(
    (
      <div
        style={{
          width: '100%',
          height: '100%',
          display: 'flex',
          flexDirection: 'column',
          justifyContent: 'space-between',
          background: '#0b0d10',
          color: '#f1f5f9',
          padding: '64px',
          fontFamily: 'system-ui, sans-serif',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: '16px' }}>
          <div
            style={{
              width: '44px',
              height: '44px',
              borderRadius: '10px',
              background: opts.accent,
              color: '#042f2e',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              fontSize: '22px',
              fontWeight: 800,
            }}
          >
            xp
          </div>
          <span style={{ fontSize: '30px', fontWeight: 700, letterSpacing: '-0.02em' }}>
            {opts.name}
          </span>
        </div>

        <div style={{ display: 'flex', flexDirection: 'column', gap: '20px' }}>
          <div
            style={{
              fontSize: '58px',
              fontWeight: 700,
              letterSpacing: '-0.03em',
              lineHeight: 1.08,
            }}
          >
            {opts.title}
          </div>
          <div
            style={{
              fontSize: '28px',
              color: '#94a3b8',
              lineHeight: 1.35,
              maxWidth: '980px',
            }}
          >
            {opts.description}
          </div>
        </div>

        <div
          style={{
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            borderTop: '1px solid #1e2530',
            paddingTop: '24px',
            fontSize: '22px',
            color: '#94a3b8',
          }}
        >
          <span>{opts.domain}</span>
          <span style={{ color: opts.accent }}>dynd.ai Python Suite</span>
        </div>
      </div>
    ),
    { width: 1200, height: 630 },
  );
}
