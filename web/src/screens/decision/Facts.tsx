import { Fragment } from "react";
import { Link } from "../../app/Link";
import { date, day } from "../../time";
import type { Days, Meets } from "../../view";
import { Citation, sourceLabel, type Source } from "./Citation";
import { key } from "./shared";

/** An option of yours, in your words, that names days on which the person is away. With no
 * `said`, the decision names them. `whole` when all its days are among them. */
type Clash = Days & { said?: string; whole: boolean };
/** The days somebody writes that they are away, now or soon. */
export type Away = Days & { text: string; source: Source; clashes?: Clash[] };

/** Something your records hold that helps with a reply. The app brings it up by itself. */
export type Fact =
  | ({ fact: "away" } & Away)
  /** What someone wrote about the same thing, with the words both share. */
  | { fact: "said"; shares: string[]; text: string; source: Source }
  /** What else is open between you and them, as Today lists it. */
  | { fact: "open"; way: "you_owe" | "owed_to_you"; what: string; due?: string | null; item: string }
  | ({ fact: "meets" } & Meets);

const span = (d: Days) => day(d.from) + (d.until === d.from ? "" : " to " + day(d.until));
export const isAway = (a: Days, name: string) => name + " is away " + span(a) + ".";
/** Said after a meeting that they will miss. */
export const butAway = (m: Meets, who: string) => (m.away ? ", but " + who + " away " + span(m.away) : "");
/** What of yours falls while they are away. */
const clashWords = (c: Clash) =>
  (c.said ? "“" + c.said + "”" : span(c) + ", which you name,") + (c.whole ? " falls in those days." : " falls partly in those days.");

/** A fact in one line of plain text, for Claude. */
export const factWords = (f: Fact, name: string) =>
  f.fact === "away" ? isAway(f, name)
    : f.fact === "said" ? sourceLabel(f.source) + ": “" + f.text + "”"
    : f.fact === "open" ? (f.way === "you_owe" ? "I owe " + name : name + " owes me") + ": " + f.what
    : "I meet " + name + " on " + date(f.at) + ": " + f.title + butAway(f, name + " is");

/** Said wherever you read how often or how fast they reply: no estimate knows of it. With no
 * estimate shown, only what falls in those days matters. */
export function AwayNote({ away, name, estimates = true }: { away: Away; name: string; estimates?: boolean }) {
  return (
    <>
      {isAway(away, name)} {away.clashes?.map((c) => <Fragment key={c.said ?? ""}><b>{clashWords(c)}</b> </Fragment>)}
      {estimates && "Reply estimates do not allow for that. "}
      <q className="ev">{away.text}</q>
      <div className="src"><Citation source={away.source} /></div>
    </>
  );
}

/** What is worth knowing before you answer `name`, each with where it comes from. */
export function Facts({ facts, person, name }: { facts: Fact[]; person: string; name: string }) {
  return (
    <ul className="learn">
      {facts.map((f) =>
        f.fact === "away" ? (
          <li key="away">
            <AwayNote away={f} name={name} />
          </li>
        ) : f.fact === "said" ? (
          <li key={f.source.record}>
            <q className="ev">{f.text}</q>
            <div className="src"><Citation source={f.source} /> · also about {f.shares.join(", ")}</div>
          </li>
        ) : f.fact === "open" ? (
          <li key={f.item}>
            {f.way === "you_owe" ? "You owe " + name : name + " owes you"}: {f.what}
            <div className="src">
              {f.due ? "Due " + day(f.due) : "No date"}
              {f.way === "you_owe" && <> · <Link href={"/chat/" + key(person) + "?ask=" + key(f.item)}>Rehearse a reply</Link></>}
            </div>
          </li>
        ) : (
          <li key={f.at}>
            You meet {name} on {date(f.at)}{butAway(f, name + " is")}.
            <div className="src">Calendar · {f.title}</div>
          </li>
        ),
      )}
    </ul>
  );
}
