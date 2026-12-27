// What the records add up to about somebody or something, one line on each topic, as your
// agent concluded it. The records it read are a click away, each with the words it went by.
import type { ReactNode } from "react";
import type { Insight } from "../view";
import { day } from "../time";
import { counted } from "./MapLevels";
import { Citation } from "./decision/Citation";

const Old = ({ k }: { k: Insight }) => (k.old ? <small> From {day(k.at)}. It may be out of date.</small> : null);

type At = { x: number; y: number };
/** The words of a line with an arrow to the end they read to: "reviews the plans of →". */
export function pointed(words: string, from: At, to: At) {
  const [across, down] = [to.x - from.x, to.y - from.y];
  if (Math.abs(across) < 6) return down > 0 ? words + " ↓" : "↑ " + words;
  return across > 0 ? words + " →" : "← " + words;
}

/** How many records some insights rest on together. */
const read = (items: Insight[]) => counted(new Set(items.flatMap((k) => k.behind.map((b) => b.source.record))).size, "record", "records");

/** The words behind one of them. `wrong` takes it back. */
function Behind({ k, wrong }: { k: Insight; wrong?: (id: string) => ReactNode }) {
  return (
    <div className="knows-behind">
      <p><b>{k.label}</b> {wrong?.(k.id)}</p>
      <ul>{k.behind.map((b) => <li key={b.source.record}><q className="ev">{b.words}</q> <small><Citation source={b.source} /></small></li>)}</ul>
    </div>
  );
}

export function Knows({ items, title, heading: H = "h4", wrong }: {
  items: Insight[];
  title: string;
  heading?: "h2" | "h3" | "h4";
  wrong?: (id: string) => ReactNode;
}) {
  return (
    <section className="brief knows" aria-label={title}>
      <H>{title}</H>
      <dl>
        {items.map((k) => (
          <div key={k.id}>
            <dt>{k.label}</dt>
            <dd>{k.says}<Old k={k} /></dd>
          </div>
        ))}
      </dl>
      <details>
        <summary>Read by your agent from {read(items)}</summary>
        {items.map((k) => <Behind key={k.id} k={k} wrong={wrong} />)}
      </details>
    </section>
  );
}

/** One of them where its topic is plain from the place it is in. */
export function Concluded({ k, wrong }: { k: Insight; wrong?: (id: string) => ReactNode }) {
  return (
    <div className="knows">
      <p>{k.says}<Old k={k} /></p>
      <details>
        <summary>Read by your agent from {read([k])}</summary>
        <Behind k={k} wrong={wrong} />
      </details>
    </div>
  );
}
