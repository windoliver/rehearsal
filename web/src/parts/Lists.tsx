import type { CSSProperties } from "react";
import type { FidelityRow, Figure, Item, Person, Series } from "../view";
import { Rich } from "./Rich";

export function Avatar({ person, large }: { person: Person; large?: boolean }) {
  return (
    <span className={large ? "av av-l" : "av"} title={person.name} aria-hidden="true">
      {person.initials}
    </span>
  );
}

export function Avatars({ people }: { people: Person[] }) {
  return (
    <span className="avs" role="img" aria-label={people.map((p) => p.name).join(", ")}>
      {people.map((p) => (
        <Avatar key={p.name} person={p} />
      ))}
    </span>
  );
}

/** The plain list: a bold line and its detail. A late item says so in its words. */
export function ItemList({ items }: { items: Item[] }) {
  return (
    <ul className="learn">
      {items.map((it, i) => (
        <li key={i} className={it.late ? "late" : undefined}>
          <b><Rich value={it.title} /></b>
          {it.detail && (
            <span>
              <Rich value={it.detail} />
            </span>
          )}
        </li>
      ))}
    </ul>
  );
}

/** Measured or stated figures, label and value. */
export function Figures({ figures }: { figures: Figure[] }) {
  return (
    <dl className="kv">
      {figures.map((f) => (
        <div key={f.label} style={{ display: "contents" }}>
          <dt>{f.label}</dt>
          <dd><Rich value={f.value} /></dd>
        </div>
      ))}
    </dl>
  );
}

/** Fidelity per person: a bar for the predicted share and a tick for the baseline. */
export function FidelityList({ rows }: { rows: FidelityRow[] }) {
  return (
    <div className="fid">
      {rows.map((r) => (
        <div key={r.person.name}>
          <Avatar person={r.person} />
          <div>
            {r.person.name}
            {r.share !== undefined && (
              <div className="meter" role="img" aria-label={`${r.share}% predicted${r.baseline !== undefined ? `, baseline ${r.baseline}%` : ""}`} style={{ "--v": r.share, "--b": r.baseline ?? 0 } as CSSProperties}>
                <i />
                {r.baseline !== undefined && <u />}
              </div>
            )}
            {r.note && <small>{r.note}</small>}
          </div>
          <b>{r.value}</b>
        </div>
      ))}
    </div>
  );
}

export function Swatch({ series }: { series: Series }) {
  return <span className={`sw s${series}`} aria-hidden="true" />;
}
