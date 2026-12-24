// The short answer about an entity: what they are working on, and what it means for you. It
// stands above every record and count. The server copies each line from a record; when no
// record says it, this says so and points at what would.
import type { ReactNode } from "react";
import { Link } from "../app/Link";
import { day } from "../time";
import type { EntityView, WorksOn } from "../view";
import { NextMeeting, shortLabel } from "./Connections";
import { Citation } from "./decision/Citation";
import { isAway } from "./decision/Facts";
import { served } from "../data/source";

/** What somebody works on, with the message that says it. Points of one message share its
 * source. `wrong` takes back a line that your agent handed in. */
export function WorkingOn({ items, wrong }: { items: WorksOn[]; wrong?: (id: string) => ReactNode }) {
  const groups: WorksOn[][] = [];
  for (const item of items) {
    const last = groups[groups.length - 1];
    if (!item.draft && last && !last[0].draft && last[0].source.record === item.source.record) last.push(item);
    else groups.push([item]);
  }
  return groups.map((group, n) => (
    <div className="works-on" key={n}>
      <ul>
        {group.map((item) => <li key={item.what}>{item.what}</li>)}
      </ul>
      <small>
        {group[0].quote && <><q className="ev">{group[0].quote}</q> · </>}
        <Citation source={group[0].source} />
        {group[0].draft && wrong && <> · Read by your agent {wrong(group[0].draft)}</>}
      </small>
    </div>
  ));
}

export function Brief({ view, heading: H = "h4", wrong }: { view: EntityView; heading?: "h2" | "h4"; wrong?: (id: string) => ReactNode }) {
  const o = view.overview!;
  const name = shortLabel(view.name);
  const person = view.kind === "person";
  const open = o.attached.find((g) => g.type === "promises");
  const nothing = !open?.total && !o.decision && !o.meets && !o.away;
  return (
    <>
      {person && (
        <section className="brief" aria-label="Working on">
          <H>Working on</H>
          {o.doing?.length ? <WorkingOn items={o.doing} wrong={wrong} /> : (
            <p>
              Not known. No message of theirs from the last 45 days says it.
              {served("sources") && <> <Link href="/sources?need=conversation">Add their latest update</Link></>}
            </p>
          )}
        </section>
      )}
      {(person || !nothing) && <section className="brief" aria-label="What matters to you">
        <H>What matters to you</H>
        {nothing && <p>Nothing is open between you and {name}.</p>}
        <ul>
          {o.decision && <li><b>To decide</b> · <Link href={"/s/" + encodeURIComponent(o.decision.id)}>{o.decision.text}</Link></li>}
          {open?.items.map((p) => (
            <li key={p.id}>
              <b>{p.way === "you_owe" ? "You owe" : name + " owes you"}</b> · {p.what}
              <small> · {p.due ? "due " + day(p.due) : "no date"}</small>
            </li>
          ))}
          {o.away && <li>{isAway(o.away, name)}</li>}
        </ul>
        {open && open.total > open.items.length && <small>{open.items.length} of {open.total.toLocaleString("en")} open</small>}
        <NextMeeting meets={o.meets} />
      </section>}
    </>
  );
}
