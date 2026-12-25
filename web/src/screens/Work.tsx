// What somebody made, and what was made about a thing: pages, changes and tickets that a
// source handed in with their author. Messages to you say only a part of what a person does.
import { Link } from "../app/Link";
import { agentServed, askToLookUp } from "../app/Agent";
import { day } from "../time";
import type { EntityView, Made } from "../view";
import { shortLabel } from "./Connections";

function Item({ m }: { m: Made }) {
  const about = [m.what, m.state, m.by, m.container, day(m.at)].filter(Boolean).join(" · ");
  const title = m.title || "Untitled";
  return (
    <li>
      {m.link ? <a href={m.link} target="_blank" rel="noreferrer">{title}</a> : title}
      <small> · {about} · <Link href={"/sources?record=" + encodeURIComponent(m.record)}>{m.source}</Link></small>
    </li>
  );
}

export function Work({ view, heading: H = "h4" }: { view: EntityView; heading?: "h2" | "h4" }) {
  const { work, profile } = view.overview!;
  const person = view.kind === "person";
  const name = shortLabel(view.name);
  const title = person ? "Their work" : "Work on it";
  const asks = agentServed();
  // A thing with nothing made about it says so only where you can do something about it.
  if (!work && !profile && !person && !asks) return null;
  return (
    <section className="brief" aria-label={title}>
      <H>{title}</H>
      {profile && (
        <p className="profile">
          {profile.text}
          <small> · <Link href={"/sources?record=" + encodeURIComponent(profile.record)}>{profile.source}</Link>, {day(profile.at)}</small>
        </p>
      )}
      {work ? (
        <>
          <ul>{work.items.map((m) => <Item key={m.record} m={m} />)}</ul>
          {work.total > work.items.length && <small>{work.items.length} of {work.total.toLocaleString("en")}, newest first</small>}
        </>
      ) : (
        <p>{person
          ? `Not looked at yet. Only messages and meetings with ${name} are here, not their code, documents or tickets.`
          : "Not looked at yet: code, documents and tickets about it."}</p>
      )}
      {asks && (
        <button type="button" className="btn btn-s" onClick={() => askToLookUp(view.name, person)}>
          {work || profile ? "Look for newer work" : "Look it up in my tools"}
        </button>
      )}
    </section>
  );
}
