import type { ReactNode } from "react";

/** A list with a count, opened and closed from its summary line. One with nothing in it is not drawn. */
export function CountedList({ name, count, note, open, children }: { name: string; count: number; note: string; open?: boolean; children: ReactNode }) {
  if (!count) return null;
  return (
    <details className="mlist" open={open}>
      <summary>
        <b>{name}</b>
        <span className="n">{count}</span>
        <small>{note}</small>
      </summary>
      {children}
    </details>
  );
}
