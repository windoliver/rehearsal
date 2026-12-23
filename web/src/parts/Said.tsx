// Claude's words in the panel, with the few marks of markdown it writes drawn: paragraphs,
// bold, code, lists, quotes and code blocks. A page of this app becomes a link. Any other
// address stays words, as everywhere in the app: a model may have copied it from a record.
import { Fragment, type ReactNode } from "react";
import { Link } from "../app/Link";

/** Bold, code, a link and a bare address, each closed on one line. A mark not yet closed stays
 * as written. */
const MARK = /(\*\*[^*\n]+\*\*|`[^`\n]+`|\[[^\]\n]+\]\([^)\s]+\)|https?:\/\/[^\s)\]"<>*`]*[^\s)\]"<>*`.,;:!?])/;
const ITEM = /^\s*(?:[-*]|(\d+)\.)\s+/;
const FENCE = /^\s*```/;
/** A draft Claude writes for you often comes as a quote. */
const QUOTE = /^\s*>\s?/;

function marked(text: string): ReactNode[] {
  // Split on one capturing group: words and marks take turns.
  return text.split(MARK).map((part, i) => {
    if (i % 2 === 0) return part;
    if (part.startsWith("**")) return <strong key={i}>{part.slice(2, -2)}</strong>;
    if (part.startsWith("`")) return <code key={i}>{part.slice(1, -1)}</code>;
    const [, words, address] = /^\[(.*)\]\((.*)\)$/.exec(part) ?? [];
    const page = ownPage(address ?? part);
    if (page) return <Link key={i} href={page}>{words ?? page}</Link>;
    return address ? <Fragment key={i}>{words} ({address})</Fragment> : part;
  });
}

/** The path of an address in this app. */
function ownPage(address: string) {
  const here = globalThis.location?.origin;
  return here && address.startsWith(here + "/") ? address.slice(here.length) : undefined;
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
    } else if (QUOTE.test(line)) {
      const quoted: string[] = [];
      for (; at < lines.length && QUOTE.test(lines[at]); at++) quoted.push(lines[at].replace(QUOTE, ""));
      blocks.push(<blockquote key={blocks.length}><Said text={quoted.join("\n")} /></blockquote>);
    } else if (ITEM.test(line)) {
      const first = ITEM.exec(line)![1];
      const items: string[] = [];
      for (; at < lines.length && ITEM.test(lines[at]) && !ITEM.exec(lines[at])![1] === !first; at++) items.push(lines[at].replace(ITEM, ""));
      const shown = items.map((x, n) => <li key={n}>{marked(x)}</li>);
      blocks.push(first ? <ol key={blocks.length} start={Number(first)}>{shown}</ol> : <ul key={blocks.length}>{shown}</ul>);
    } else {
      const words: string[] = [];
      for (; at < lines.length && lines[at].trim() && ![ITEM, FENCE, QUOTE].some((mark) => mark.test(lines[at])); at++)
        words.push(lines[at].replace(/^#{1,6}\s+(.+)$/, "**$1**"));
      blocks.push(<p key={blocks.length}>{marked(words.join("\n"))}</p>);
    }
  }
  return <>{blocks}</>;
}
