import { expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Said } from "../src/parts/Said";
import { type Item, Step } from "../src/app/Agent";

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

// A draft it writes for you came with its ">" marks on every line.
test("a quoted draft is drawn as a quote", () => {
  expect(html("Here it is:\n> Hi Maya,\n> **Friday** works.\n>\n> Sam\n\nSend it today.")).toBe(
    "<p>Here it is:</p><blockquote><p>Hi Maya,\n<strong>Friday</strong> works.</p><p>Sam</p></blockquote><p>Send it today.</p>",
  );
});

// Claude names the page that shows more. Its address stood there as words to copy.
test("a page of this app is a link, and no other address is", () => {
  vi.stubGlobal("location", { origin: "http://127.0.0.1:4000" });
  const at = "http://127.0.0.1:4000/s/sit-1";
  expect(html(`See [the decision](${at}).`)).toBe('<p>See <a href="/s/sit-1">the decision</a>.</p>');
  expect(html(`- Decision: ${at}.`)).toBe('<ul><li>Decision: <a href="/s/sit-1">/s/sit-1</a>.</li></ul>');
  expect(html("http://127.0.0.1:4000.example.org/s/x http://127.0.0.1:9/s/x")).not.toContain("<a");
  vi.unstubAllGlobals();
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

// What Claude did stood in the panel as the raw input of a tool.
test("a step says what was done, and keeps what it was given folded", () => {
  const step = (text: string, state: Item["state"]) => renderToStaticMarkup(<Step item={{ id: 1, who: "tool", text, state }} />);
  expect(step('rehearsal · check_guidance: {"message":"When?","person":"maya"}', "done")).toBe(
    '<details class="agent-tool" data-state="done"><summary>Rehearsal · check guidance</summary><code>{&quot;message&quot;:&quot;When?&quot;,&quot;person&quot;:&quot;maya&quot;}</code></details>',
  );
  // A command and a path say it best themselves.
  expect(step("Bash: ls docs: all", "running")).toBe(
    '<p class="agent-tool" data-state="running">Bash: ls docs: all<span class="agent-tag"> · running</span></p>',
  );
  expect(step("rehearsal · get_scope", "failed")).toBe(
    '<p class="agent-tool" data-state="failed">Rehearsal · get scope<span class="agent-tag"> · failed</span></p>',
  );
});
