import { useState } from "react";
import { Section, useRemote } from "./shared";

/** What `GET /status-note` returns (issue 137). */
type Note = { limit: number; order: string; left_out: number; text: string };

/** Rows for a browser that cannot size the box to its text: each line, wrapped at about
 * the narrow column's width. */
const rows = (text: string) =>
  Math.min(24, Math.max(9, text.split("\n").reduce((n, line) => n + Math.max(1, Math.ceil(line.length / 36)), 0)));

/** A draft status note of the week, for someone else: the draft to edit, a Copy button,
 * and the rule that orders its lines. Your edits stay while the draft refreshes. Nothing
 * is sent. */
export function StatusNote() {
  const { data: note } = useRemote<Note>("/status-note");
  const [edited, edit] = useState<{ text: string; sources: Map<string, number> } | null>(null);
  const [copied, copy] = useState("");
  if (!note) return null;
  // Only abbreviate the app-generated citation suffix. Keep the original
  // record keys locally available, and leave the user's edits untouched.
  const ids = new Map<string, number>();
  const draft = note.text.replace(/\[([\w., -]+)\]$/gm, (_, refs: string) =>
    "[" + refs.split(", ").map(id => {
      if (!/^(?:app-)?[a-f0-9]{64}$/i.test(id)) return id;
      if (!ids.has(id)) ids.set(id, ids.size + 1);
      return "Source " + ids.get(id);
    }).join(", ") + "]"
  );
  // Keep references tied to the version being edited even while Today refreshes.
  const text = edited?.text ?? draft;
  const sources = edited?.sources ?? ids;
  return (
    <Section id="today.note" title="Status note" note="Last 7 days">
      <div className="interview status-note">
        <label>
          Draft for someone else
          <textarea
            name="status-note"
            rows={rows(text)}
            value={text}
            onChange={(e) => {
              edit({ text: e.target.value, sources });
              copy("");
            }}
          />
        </label>
        <div className="actions">
          <button
            className="btn btn-s"
            onClick={async () => {
              try {
                await navigator.clipboard.writeText(text);
                copy("Copied");
              } catch {
                copy("Copy unavailable");
              }
            }}
          >
            Copy
          </button>
          {edited !== null && (
            <button className="btn btn-s" onClick={() => edit(null)}>
              Back to the draft
            </button>
          )}
          <span role="status" className="src">
            {copied || "Nothing is sent."}
          </span>
        </div>
        {note.left_out > 0 && (
          <p className="src">
            {note.left_out} more {note.left_out === 1 ? "line is" : "lines are"} left out, past the limit of {note.limit}.
          </p>
        )}
        <details className="src" style={{ overflowWrap: "anywhere" }}>
          <summary>Order and sources</summary>
          <p>{note.order}</p>
          {Array.from(sources, ([id, n]) => <p key={id}>Source {n} · <code>{id}</code></p>)}
        </details>
      </div>
    </Section>
  );
}
