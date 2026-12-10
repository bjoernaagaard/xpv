export function PeleDiagramElement(props: { 'data-svg'?: string }) {
  const svg = props['data-svg'] ?? '';
  return (
    <div
      className="pele-diagram not-prose my-6 overflow-x-auto rounded-xl border border-fd-border bg-fd-card p-4"
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
}
