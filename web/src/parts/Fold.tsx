import { useState, type ReactNode } from "react";

/** The folds you opened, kept while the app is open: a refresh, a return to this tab or
 * the next decision finds them as you left them. */
const opened = new Set<string>();

/** A panel folded to its title: supporting detail, one press away. With `lazy`, what is
 * inside is drawn, and read from the server, only once it is open. */
export function Fold({ id, title, note, lazy, children }: { id: string; title: string; note?: ReactNode; lazy?: boolean; children: ReactNode }) {
  const [open, set] = useState(() => opened.has(id));
  const titleId = id.replace(".", "-") + "-title";
  return (
    <details
      className="panel fold"
      data-panel={id}
      data-state="filled"
      aria-labelledby={titleId}
      open={open}
      onToggle={(e) => {
        const now = e.currentTarget.open;
        if (now) opened.add(id);
        else opened.delete(id);
        set(now);
      }}
    >
      <summary className="panel-h">
        <h2 id={titleId}>{title}</h2>
        {note && <span>{note}</span>}
      </summary>
      {(open || !lazy) && <div className="panel-b">{children}</div>}
    </details>
  );
}
