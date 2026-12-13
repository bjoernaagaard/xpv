import { remarkCodeTab } from 'fumadocs-core/mdx-plugins';
import { defineConfig } from 'fumadocs-mdx/config';
import { remarkPeleMermaid } from './shell/pele-remark.mjs';

export default defineConfig({
  mdxOptions: {
    remarkPlugins: [remarkCodeTab, remarkPeleMermaid],
  },
});
