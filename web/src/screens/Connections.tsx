import { Pixel } from "../parts/Pixel";
import { useRef, useState } from "react";
import type { At, EntityView, Linked, Overview, Totals } from "../view";
import { Link } from "../app/Link";
import { date, datedDay, day } from "../time";
import { navigate } from "../app/router";
import { served } from "../data/source";
import { amount, range } from "./decision/shared";
import { post } from "./erase";
import type { useIntake } from "./intake";
import { butAway } from "./decision/Facts";

// Keep the original address visible. A short label is only a display aid.
export function shortLabel(name: string) {
  if (!name.includes("@") || name.startsWith("@")) return name;
  return name
    .split("@")[0]
    .replace(/[._-]+/g, " ")
    .replace(/\b[a-z]/g, (x) => x.toUpperCase());
}

/** What a record is: how a message went, or the name of an event a pack declares. */
export const recordName = (r: Overview["recent"][number]) => r.direction === "Event" ? r.title : r.direction;

/** How often someone writes back to you, whatever they write: what a comparison about them
 * starts from. */
export function answersYou(v: Pick<EntityView, "modelled">): string | undefined {
  const { counted: c, unit } = v.modelled.find((m) => m.part === "people/replied")?.method ?? {};
  if (!c) return;
  const half = c.median != null && unit ? `, half of those within ${amount(c.median, unit)}` : "";
  return `They wrote back within ${range(c.days, c.days, "days")} after ${c.replies} of the ${c.asks} messages you sent only to them${half}.`;
}

/** Who wrote a record or, where a list does not say so, what it is. */
export function wroteIt(r: Overview["recent"][number]) {
  const by = (r.by ?? []).map(shortLabel);
  return by.length > 3 ? `${by.slice(0, 3).join(", ")} and ${by.length - 3} more` : by.join(", ") || recordName(r);
}

/** A link in words. One you stated also says what the records of both ends show. */
export const linkLabel = (l: Pick<Linked, "known" | "label" | "together" | "common">) =>
  l.known === "observed" ? l.label : [l.label, ...inRecords(l)].join(" · ");

/** The same, with the name of what says most of the two and, for a draft, that it is one. */
export const tieWords = (l: Parameters<typeof linkLabel>[0] & Pick<Linked, "on" | "topics">) =>
  [linkLabel(l), l.on && `${l.topics > 1 ? "such as " : ""}“${l.on}”`, l.known === "assumed" && "assumed, not confirmed"].filter(Boolean).join(" · ");

/** What is behind a link: what both ends are on, then what other records of them both hold. */
export const inRecords = (l: Pick<Linked, "together" | "common">) => [l.together, l.common?.label].filter((words) => words != null);

const KNOWN = {
  confirmed: "Confirmed by you · since ",
  observed: "Seen in records, not confirmed as a relation · since ",
  assumed: "Assumed, not confirmed · drafted ",
};

/** How a link is known. One only seen in records, or only drafted, is never worded as a
 * relation you confirmed. */
export const howKnown = (l: Pick<Linked, "known" | "since">) => KNOWN[l.known] + day(since(l));

/** When a link began. A date you gave one in a file is midnight UTC: it is that day. */
export const since = (l: Pick<Linked, "known" | "since">) =>
  l.known === "confirmed" && l.since.endsWith("T00:00:00Z") ? l.since.slice(0, 10) : l.since;

export function Exchange({ data: a, name }: { data: Totals; name: string }) {
  const total = a.sent + a.received;
  return (
    <div className="exchange">
      {a.turns && !total ? (
        <div className="contact-dot">
          <Pixel icon="mail" />
          Transcript
        </div>
      ) : (
        <div className="contact-dot">
          <Pixel icon="you" />
          You
        </div>
      )}
      <div className="exchange-track">
        {total > 0 && (
          <>
            <div className="exchange-labels">
              <span>{a.sent} sent</span>
              <span>{a.received} received</span>
            </div>
            <div className="exchange-bar" aria-hidden="true">
              <i style={{ width: (100 * a.sent) / total + "%" }} />
            </div>
          </>
        )}
        {a.turns > 0 && <div className="turn-count">{a.turns} turns</div>}
        {a.meetings > 0 && (
          <small>
            {a.meetings} calendar {a.meetings === 1 ? "event" : "events"}
          </small>
        )}
      </div>
      <div className="contact-dot">
        <Pixel icon="person" />
        {name}
      </div>
    </div>
  );
}

export function NextDecision({ id, name, decision, comparison }: {
  id: string; name: string; decision?: Overview["decision"];
  comparison?: { question: string; moves: string[] };
}) {
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState("");
  const question = decision?.text || (comparison ? `${name} · ${comparison.question}` : `Should I follow up with ${shortLabel(name)} now?`);
  async function compare() {
    setWaiting(true);
    setError("");
    try {
      const { described } = await post<{ described: string }>("/recommend", { text: question, about: id, wait_ms: 0 });
      navigate("/s/" + encodeURIComponent(described));
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not start a comparison.");
      setWaiting(false);
    }
  }
  return (
    <div className="review-next">
      <Pixel icon="compare" />
      <div>
        <small>{decision ? "Open decision" : "Suggested question"}</small>
        <b>{question}</b>
        <p>{decision ? "Resume the comparison." : comparison
          ? comparison.moves.join(" · ")
          : "Compare sending now, asking first and waiting. Nothing is sent."}</p>
        {!decision && !comparison && (
          <details>
            <summary>What will be simulated?</summary>
            <p>
              Will a reply arrive within two days? Rehearsal starts with default reply rates and delays. Records and notes provide
              context. A single exchange cannot establish a pattern.
            </p>
          </details>
        )}
        {error && <p role="alert">{error}</p>}
      </div>
      {decision ? (
        <Link href={"/s/" + encodeURIComponent(decision.id)} className="btn btn-p">
          Compare choices
        </Link>
      ) : (
        <button className="btn btn-p" disabled={waiting} onClick={compare}>
          {waiting ? "Comparing…" : "Compare choices"}
        </button>
      )}
    </div>
  );
}

function LinkEditor({ data: a, intake }: { data: Overview; intake: ReturnType<typeof useIntake> }) {
  if (!a.outgoing?.length) return null;
  return (
    <details className="history">
      <summary>Review connections</summary>
      <p>These are assumptions. A link needs a rule in the model to affect a simulation.</p>
      {a.outgoing.map(({ previous, name }, index) => (
        <form
          className="interview"
          key={JSON.stringify([index, previous])}
          onSubmit={(e) => {
            e.preventDefault();
            const form = new FormData(e.currentTarget);
            void intake.act("connection", {
              entity: a.node.id,
              previous,
              direction: form.get("direction"),
              strength: form.get("strength"),
            });
          }}
        >
          <b>
            {previous.label} → {name}
          </b>
          <div className="interview-fields">
            <label>
              Direction
              <select name="direction" defaultValue={previous.direction}>
                <option value="up">Increases</option>
                <option value="down">Decreases</option>
              </select>
            </label>
            <label>
              Strength
              <select name="strength" defaultValue={previous.strength}>
                <option value="weak">Weak</option>
                <option value="medium">Medium</option>
                <option value="strong">Strong</option>
              </select>
            </label>
          </div>
          <div className="actions">
            <button className="btn" disabled={intake.busy}>
              Save connection
            </button>
            <button type="button" className="btn" disabled={intake.busy} aria-label={`Remove ${previous.label} → ${name}`}
              onClick={() => void intake.act("unlink", { entity: a.node.id, previous })}>
              Remove
            </button>
          </div>
        </form>
      ))}
    </details>
  );
}

/** The next meeting that they are in too. */
export const NextMeeting = ({ meets }: Pick<Overview, "meets">) =>
  meets ? <p>You meet next on {date(meets.at)} · {meets.title}{butAway(meets, "they are")}</p> : null;

/** What you stated before of the same situation. */
type Held = { id: string; when: string; then: string; at: At };

export function Relationship({
  overview: a,
  name,
  person,
  intake,
}: {
  overview: Overview;
  name: string;
  person: boolean;
  intake: ReturnType<typeof useIntake>;
}) {
  const [editing, edit] = useState(false);
  // What the card holds of the same situation. You say what holds now.
  const [held, hold] = useState<Held[]>();
  const form = useRef<HTMLFormElement>(null);
  function said() {
    const fields = new FormData(form.current!);
    return { entity: a.node.id, when: fields.get("when"), then: fields.get("then") };
  }
  function close() {
    hold(undefined);
    edit(false);
  }

  const short = shortLabel(name);
  const { node } = a;
  // A record can name them without a word between you.
  const last = node.totals.turns ? "Imported " + day(node.last)
    : node.exchanged ? "Last message " + day(node.exchanged) : "Last record " + day(node.last);
  return (
    <section aria-label="Relationship overview" className="relationship">
      <div className="contact-grid">
        {person && (
          <div className="portrait">
            <h2>Communication</h2>
            <NextMeeting meets={a.meets} />
            {a.recent.length > 0 ? (
              <details className="more-records">
                <summary>How much you wrote, and about what</summary>
                <Exchange data={a.node.totals} name={short} />
                <p className="src">
                  {last} · {a.node.sources.join(" · ")}
                </p>
                {a.topics.length > 0 && (
                  <div className="subject-tags">
                    {a.topics.map((t) => (
                      <span key={t.name}>
                        {t.name} · {t.count}
                      </span>
                    ))}
                  </div>
                )}
              </details>
            ) : (
              <p>
                No matching conversations yet. <Link href="/sources">Add a source</Link> to see activity here.
              </p>
            )}
            {a.links.length > 0 && <h3>Connections</h3>}
            {a.links.map((l, index) => (
              <div key={index} className="connection-line">
                <span>{short}</span>
                <span aria-hidden="true">{l.known === "observed" ? "↔" : l.incoming ? "←" : "→"}</span>
                <Link href={`/world/${l.kind}/${l.id}`}>{shortLabel(l.name)}</Link>
                <small>
                  {l.known === "observed" ? "Observed" : l.known === "assumed" ? "Assumed, not confirmed" : l.incoming ? "Incoming link" : "Outgoing link"} · {linkLabel(l)}
                </small>
              </div>
            ))}
            <LinkEditor data={a} intake={intake} />
          </div>
        )}
        {!person && a.links.length > 0 && (
          <div className="portrait">
            <h2>Connections</h2>
            {a.links.map((l, index) => (
              <p key={index}>
                <Link href={`/world/${l.kind}/${l.id}`}>{l.name}</Link> {l.known === "observed" ? "↔" : l.incoming ? "→" : "←"} {name} · {linkLabel(l)}
                {l.known === "assumed" && " · assumed, not confirmed"}
              </p>
            ))}
            <LinkEditor data={a} intake={intake} />
          </div>
        )}
        <div className="portrait">
          <h2>{person || a.recent.length ? "Recent evidence" : "Your observations"}</h2>
          {/* A person's newest message is quoted above. A measurement is what a thing's page is for. */}
          {a.recent.slice(0, person ? 0 : 2).map((event, n) => (
            <div className="source-line" key={n}>
              <small>
                {event.direction === "Transcript" ? "Transcript · imported" : recordName(event)} {date(event.at)} · {event.source}
              </small>
              <p>{event.body || event.title}</p>
            </div>
          ))}
          {a.recent.length > (person ? 0 : 2) && (
            <details className="more-records">
              <summary>{person ? "Recent records" : "Earlier evidence"}</summary>
              {a.recent.slice(person ? 0 : 2).map((event, n) => (
                <div className="source-line" key={n}>
                  <small>
                    {recordName(event)} · {date(event.at)} · {event.source}
                  </small>
                  <p>{event.body || event.title}</p>
                </div>
              ))}
            </details>
          )}
          {!a.recent.length && (
            <p>
              {person ? "Start with an exchange or add an observation below." : "Describe what happened under specific conditions."}
            </p>
          )}
          {!editing ? (
            <button type="button" className="btn" onClick={() => edit(true)}>
              Add an observation
            </button>
          ) : (
            <form
              className="interview"
              ref={form}
              onInput={() => hold(undefined)}
              onSubmit={async (e) => {
                e.preventDefault();
                const reply = await intake.act("observe", { ...said(), both: !!held });
                if (reply && reply.held) hold(reply.held as Held[]);
                else if (reply) close();
              }}
            >
              {a.observation && <p>Based on these two messages. Check or adjust the timing before saving.</p>}
              <label>
                When
                <input
                  autoFocus
                  name="when"
                  defaultValue={a.observation && "I sent a message on " + datedDay(a.observation.sent)}
                  required
                  placeholder={person ? "I send a review request" : "A shipment arrives after noon"}
                />
              </label>
              <label>
                Then
                <input
                  name="then"
                  defaultValue={a.observation?.then}
                  required
                  placeholder={person ? "Asks for one section at a time" : "Processing starts the next day"}
                />
              </label>
              {held && (
                <div role="status" className="held">
                  <b>The card already says this of it:</b>
                  <ul className="learn">
                    {held.map((h) => (
                      <li key={h.id}>
                        {h.when} → <b>{h.then}</b>
                        <span>Your statement · {day(h.at)}</span>{" "}
                        <button type="button" className="btn btn-s" disabled={intake.busy}
                          onClick={async () => (await intake.act("edit", { ...said(), id: h.id })) && close()}>
                          Replace it
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              <div className="actions">
                <button className="btn btn-p" disabled={intake.busy}>
                  {held ? "Keep both" : "Save observation"}
                </button>
                <button type="button" className="btn" onClick={close}>
                  Cancel
                </button>
              </div>
            </form>
          )}
        </div>
      </div>
      {person && served("today") && <NextDecision id={a.node.id} name={name} decision={a.decision} />}
    </section>
  );
}
