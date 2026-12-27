// The short answer about an entity: what the records add up to, and what it means for you.
// It stands above every record and count. Until an agent has read them, it says what they
// write that they work on, copied from a record, or that no record says it.
import type { ReactNode } from "react";
import { Link } from "../app/Link";
import { ago, day } from "../time";
import type { EntityView, Told, WorksOn } from "../view";
import { NextMeeting, shortLabel } from "./Connections";
import { Citation } from "./decision/Citation";
import { isAway } from "./decision/Facts";
import { served } from "../data/source";
import { Knows } from "./Knows";
import { counted } from "./MapLevels";
import { Work } from "./Work";

/** A report older than this may be out of date. */
const CURRENT = 14 * 86_400_000;
export const isCurrent = (at: string) => Date.now() - new Date(at).getTime() <= CURRENT;

const Line = ({ told }: { told: Told }) => (
  <>{told.what}{told.passed && <> <small className="passed">{day(told.passed)} has passed</small></>}</>
);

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
      {!isCurrent(group[0].at) && <p className="src">From {day(group[0].at)}, {ago(group[0].at)}. It may be out of date.</p>}
      <ul>
        {group.map((item) => (
          <li key={item.what}>
            <Line told={item} />
            {item.owner && <small> · owner {item.owner}</small>}
            {!!item.under?.length && <ul>{item.under.map((u) => <li key={u.what}><Line told={u} /></li>)}</ul>}
          </li>
        ))}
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
  const nothing = !open?.total && !o.decision && !o.meets && !o.away && !o.yours;
  // What they are after stands in place of the points of their report, which it was read from.
  const focus = o.knows?.some((k) => k.topic === "focus" && !k.old);
  return (
    <>
      {o.knows && <Knows title={"What to know"} items={o.knows} heading={H} wrong={wrong} />}
      {person && !focus && (
        <section className="brief" aria-label="Working on">
          <H>Working on</H>
          {o.doing?.length ? <WorkingOn items={o.doing} wrong={wrong} /> : (
            o.yours ? <p>Their newest report names only work of yours.</p> : <p>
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
        {o.yours && <>
          <p>Yours in their report</p>
          <WorkingOn items={o.yours.map((item) => ({ ...item, owner: undefined }))} />
        </>}
        <NextMeeting meets={o.meets} />
      </section>}
      {focus && !!o.doing?.length && (
        <details className="brief">
          <summary>Their own report · {counted(o.doing.length, "point", "points")}</summary>
          <WorkingOn items={o.doing} wrong={wrong} />
        </details>
      )}
      <Work view={view} heading={H} />
    </>
  );
}

/** Somebody with no statement: what one is, and where to add it. A thing needs none. */
export function NoStatement({ view }: { view: EntityView }) {
  if (view.kind !== "person" || !view.overview) return null;
  return (
    <>
      <h4>Key statements</h4>
      <p>
        None yet. A statement says what they do when something happens.{" "}
        <Link href={"/world/person/" + encodeURIComponent(view.overview.node.id)}>Add what you noticed</Link>
      </p>
    </>
  );
}
