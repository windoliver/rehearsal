// Claude's words in the panel, with the few marks of markdown it writes drawn: paragraphs,
// bold, code, lists and code blocks. Nothing becomes a link or markup. An address stays
// words, as everywhere in the app: a model may have copied it from a record.
import { Fragment, type ReactNode } from "react";

/** Bold, code and a link, each closed on one line. A mark not yet closed stays as written. */
const MARK = /(\*\*[^*\n]+\*\*|`[^`\n]+`|\[[^\]\n]+\]\([^)\s]+\))/;
const ITEM = /^\s*(?:[-*]|(\d+)\.)\s+/;
const FENCE = /^\s*```/;

function marked(text: string): ReactNode[] {
  // Split on one capturing group: words and marks take turns.
  return text.split(MARK).map((part, i) => {
    if (i % 2 === 0) return part;
    if (part.startsWith("**")) return <strong key={i}>{part.slice(2, -2)}</strong>;
    if (part.startsWith("`")) return <code key={i}>{part.slice(1, -1)}</code>;
    const [, words, address] = /^\[(.*)\]\((.*)\)$/.exec(part)!;
    return <Fragment key={i}>{words} ({address})</Fragment>;
  });
}

export function Said({ text }: { text: string }) {
  const lines = text.split("\n");
  const blocks: ReactNode[] = [];
  let at = 0;
  while (at < lines.length) {
    const line = lines[at];
    if (!line.trim()) {
      at++;
    } else if (FENCE.test(line)) {
      const code: string[] = [];
      for (at++; at < lines.length && !FENCE.test(lines[at]); at++) code.push(lines[at]);
      at++;
      blocks.push(<pre key={blocks.length}><code>{code.join("\n")}</code></pre>);
    } else if (ITEM.test(line)) {
      const first = ITEM.exec(line)![1];
      const items: string[] = [];
      for (; at < lines.length && ITEM.test(lines[at]) && !ITEM.exec(lines[at])![1] === !first; at++) items.push(lines[at].replace(ITEM, ""));
      const shown = items.map((x, n) => <li key={n}>{marked(x)}</li>);
      blocks.push(first ? <ol key={blocks.length} start={Number(first)}>{shown}</ol> : <ul key={blocks.length}>{shown}</ul>);
    } else {
      const words: string[] = [];
      for (; at < lines.length && lines[at].trim() && !ITEM.test(lines[at]) && !FENCE.test(lines[at]); at++)
        words.push(lines[at].replace(/^#{1,6}\s+(.+)$/, "**$1**"));
      blocks.push(<p key={blocks.length}>{marked(words.join("\n"))}</p>);
    }
  }
  return <>{blocks}</>;
}
