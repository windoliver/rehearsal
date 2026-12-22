import { Link } from "../../app/Link";
import { date, day } from "../../time";
import { Citation, type Source } from "./Citation";
import { key } from "./shared";

/** Something your records hold that helps with a reply. The app brings it up by itself. */
export type Fact =
  /** What someone wrote about the same thing, with the words both share. */
  | { fact: "said"; shares: string[]; text: string; source: Source }
  /** What else is open between you and them, as Today lists it. */
  | { fact: "open"; way: "you_owe" | "owed_to_you"; what: string; due?: string | null; item: string }
  /** The next meeting that they are in too. */
  | { fact: "meets"; title: string; at: string };

/** What is worth knowing before you answer `name`, each with where it comes from. */
export function Facts({ facts, person, name }: { facts: Fact[]; person: string; name: string }) {
  return (
    <ul className="learn">
      {facts.map((f) =>
        f.fact === "said" ? (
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
            You meet {name} on {date(f.at)}.
            <div className="src">Calendar · {f.title}</div>
          </li>
        ),
      )}
    </ul>
  );
}
