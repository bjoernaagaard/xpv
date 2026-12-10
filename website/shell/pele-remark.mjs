import { createHash } from 'node:crypto';
import { PeleError, render } from 'pele';

function visitCodeNodes(node, cb) {
  if (!node || typeof node !== 'object') return;
  if (node.type === 'code') {
    cb(node);
    return;
  }
  if (Array.isArray(node.children)) {
    for (const child of node.children) {
      visitCodeNodes(child, cb);
    }
  }
}

export function remarkPeleMermaid() {
  return (tree, file) => {
    const filePath = file?.path || 'unknown';
    let index = 0;

    visitCodeNodes(tree, (node) => {
      if (node.lang !== 'mermaid') return;
      const digest = createHash('sha256')
        .update(filePath)
        .update('\0')
        .update(String(index++))
        .update('\0')
        .update(node.value ?? '')
        .digest('hex')
        .slice(0, 8);
      const idPrefix = `p${digest}`;

      try {
        const { svg } = render(node.value ?? '', { idPrefix });
        node.type = 'peleDiagram';
        node.value = '';
        node.data = {
          hName: 'pele-diagram',
          hProperties: { 'data-svg': svg },
        };
      } catch (error) {
        if (error instanceof PeleError) {
          const location = error.line > 0 ? `:${error.line}:${error.column}` : '';
          throw new Error(
            `pele failed on mermaid block in ${filePath}${location}: ${error.message}`,
            { cause: error },
          );
        }
        throw error;
      }
    });
  };
}
