import { metaSchema, pageSchema } from 'fumadocs-core/source/schema';
import { remarkCodeTab } from 'fumadocs-core/mdx-plugins';
import { defineConfig, defineDocs } from 'fumadocs-mdx/config';
import { remarkPeleMermaid } from './shell/pele-remark.mjs';

export const docs = defineDocs({
  dir: 'content/docs',
  docs: {
    schema: pageSchema.passthrough(),
    postprocess: {
      includeProcessedMarkdown: true,
    },
  },
  meta: {
    schema: metaSchema,
  },
});

export default defineConfig({
  mdxOptions: {
    remarkPlugins: [remarkCodeTab, remarkPeleMermaid],
  },
});
