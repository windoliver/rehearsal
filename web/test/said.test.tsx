import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Said } from "../src/parts/Said";

const html = (text: string) => renderToStaticMarkup(<Said text={text} />);

// What Claude wrote in the panel on a first run: its marks were shown as asterisks.
test("a reply's bold, lists and code are drawn, not shown as marks", () => {
  expect(html("**Missing**\n- Gmail and WhatsApp\n- A calendar")).toBe(
    "<p><strong>Missing</strong></p><ul><li>Gmail and WhatsApp</li><li>A calendar</li></ul>",
  );
  expect(html("After you answer:\n1. Show what I plan to read.\n2. Draft the people.")).toBe(
    '<p>After you answer:</p><ol start="1"><li>Show what I plan to read.</li><li>Draft the people.</li></ol>',
  );
  expect(html("Run `rehearsal up` first.\n\n```\nrehearsal status\n```")).toBe(
    "<p>Run <code>rehearsal up</code> first.</p><pre><code>rehearsal status</code></pre>",
  );
  expect(html("## Sources\nTwo lines\nin one paragraph.")).toBe("<p><strong>Sources</strong>\nTwo lines\nin one paragraph.</p>");
});

// An address a model writes may come from a record. The app opens none of them.
test("a link stays words, and markup stays text", () => {
  expect(html("Open [Connectors](https://claude.ai/settings/connectors).")).toBe(
    "<p>Open Connectors (https://claude.ai/settings/connectors).</p>",
  );
  expect(html("<b>hi</b> **<i>x</i>**")).toBe("<p>&lt;b&gt;hi&lt;/b&gt; <strong>&lt;i&gt;x&lt;/i&gt;</strong></p>");
});

// Mid-stream, a mark not yet closed is left as it came.
test("an unfinished mark is shown as written", () => {
  expect(html("**Conn")).toBe("<p>**Conn</p>");
});
