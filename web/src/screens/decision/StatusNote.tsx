import { useState } from "react";
import { Section, useRemote } from "./shared";
import { Citation, sourceLabel, type Source } from "./Citation";

/** What `GET /view/today/status-note` returns (issue 137). */
type Note = {
  limit: number;
  order: string;
  left_out: number;
  text: string;
  sources: (Source | null)[];
  /** The record key behind each numbered source, for the closed disclosure. A decision is
   * named there by its words and day instead. */
  keys?: string[];
};

/** Rows for a browser that cannot size the box to its text: each line, wrapped at about
 * the narrow column's width. */
const rows = (text: string) =>
  Math.min(24, Math.max(9, text.split("\n").reduce((n, line) => n + Math.max(1, Math.ceil(line.length / 36)), 0)));

/** The records behind the numbers in the note. More than a few fold, so the draft leads. */
export function NoteSources({ sources }: { sources: (Source | null)[] }) {
  const list = (
    <ul className="learn" aria-label="Note sources">
      {sources.map((source, i) => (
        <li key={i} className="src"><Citation source={source} number={i + 1} /></li>
      ))}
    </ul>
  );
  if (sources.length <= 3) return sources.length ? list : null;
  return (
    <details className="src">
      <summary>{sources.length} sources</summary>
      {list}
    </details>
  );
}

/** A draft status note of the week, for someone else: the draft to edit, a Copy button,
 * and the rule that orders its lines. Your edits stay while the draft refreshes. Nothing
 * is sent. */
export function StatusNote() {
  const { data } = useRemote<Note>("/view/today/status-note?citations=numbered");
  // An edit keeps the source numbers it started with, even if a sync reorders the week.
  const [edited, edit] = useState<Note | null>(null);
  const [copied, copy] = useState("");
  const note = edited ?? data;
  if (!note) return null;
  const { text } = note;
  // Every line cites a record, so a note with no source has no line to edit or copy.
  const [heading, ...rest] = text.trim().split("\n");
  if (!note.sources.length && !note.left_out)
    return (
      <Section id="today.note" title="Status note" note="Last 7 days">
        <p className="src">{rest.join(" ").trim() || heading}</p>
      </Section>
    );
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
              edit({ ...note, text: e.target.value });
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
        <NoteSources sources={note.sources} />
        {note.left_out > 0 && (
          <p className="src">
            {note.left_out} more {note.left_out === 1 ? "line is" : "lines are"} left out, past the limit of {note.limit}.
          </p>
        )}
        <details className="src" style={{ overflowWrap: "anywhere" }}>
          <summary>Order and sources</summary>
          <p>{note.order}</p>
          {note.keys?.map((id, i) => {
            const source = note.sources[i];
            return <p key={id}>Source {i + 1} · {source?.words ? sourceLabel(source) : <code>{id}</code>}</p>;
          })}
        </details>
      </div>
    </Section>
  );
}
