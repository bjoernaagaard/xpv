import defaultMdxComponents from 'fumadocs-ui/mdx';
import type { MDXComponents } from 'mdx/types';
import { PeleDiagramElement } from '@/shell/Mermaid';
import { BeforeAfterDiff } from './BeforeAfterDiff';
import { ColorSwatchBar } from './ColorSwatchBar';
import { RuleExplorer } from './RuleExplorer';

export function getMDXComponents(components?: MDXComponents): MDXComponents {
  return {
    ...defaultMdxComponents,
    'pele-diagram': PeleDiagramElement,
    BeforeAfterDiff,
    ColorSwatchBar,
    RuleExplorer,
    ...components,
  };
}
