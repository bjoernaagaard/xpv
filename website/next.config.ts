import { packageVersion } from './scripts/check-version.mjs';
import { createMDX } from 'fumadocs-mdx/next';
import type { NextConfig } from 'next';

const withMDX = createMDX();

const config: NextConfig = {
  output: 'export',
  env: { NEXT_PUBLIC_DOCS_VERSION: packageVersion() },
  trailingSlash: true,
  images: { unoptimized: true },
  reactStrictMode: true,
};

export default withMDX(config);
