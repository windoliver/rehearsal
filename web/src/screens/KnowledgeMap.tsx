// One neighbourhood at a time. The entity view is the same local, access-checked
// projection as the card. No graph database, external layout service or shadow copy.
import { useRef, useState, type ReactNode } from "react";
import { Link } from "../app/Link";
import { navigate, useLocation } from "../app/router";
import { served, useView } from "../data/source";
import { Pixel } from "../parts/Pixel";
import type { EntityView, Graph, GraphNode, Overview } from "../view";
import { shortLabel } from "./Connections";
import type { Comparison } from "./decision/Compare";
import { percent, sentence, useRemote } from "./decision/shared";
import "../styles/knowledge.css";

const focusUrl = (id: string) => "/world?focus=" + encodeURIComponent(id);
const cardUrl = (n: GraphNode) => "/world/" + n.kind + "/" + encodeURIComponent(n.id);
const stamp = (at: string) => at.slice(0, 10) + " · " + at.slice(11, 16) + " UTC";

export function KnowledgeMap({ graph }: { graph: Graph }) {
  const params = new URLSearchParams(useLocation().search);
  const mine = params.has("me");
  const requested = params.get("focus");
  const [models, showModels] = useState(true);
  const [query, search] = useState("");
  const [browsing, browse] = useState(false);
  const newest = [...(graph.activity ?? [])].sort((a, b) => b.last.localeCompare(a.last))[0];
  const focus = requested === null || mine
    ? graph.nodes.find((n) => n.id === newest?.id) ?? graph.nodes[0]
    : graph.nodes.find((n) => n.id === requested);
  if (!focus) return <p role="status">This card is unavailable. <Link href="/world">Open map</Link></p>;
  const matches = graph.nodes.filter((n) => (n.label + " " + n.kind).toLowerCase().includes(query.trim().toLowerCase()));
  function visit(id: string) {
    search("");
    browse(false);
    navigate(focusUrl(id));
  }
  return (
    <div className="km">
      <div
        className="km-search"
        onBlur={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget)) browse(false);
        }}
      >
        <input
          type="search"
          aria-label="Find an entity"
          placeholder="Find a person, project or type…"
          value={query}
          onFocus={() => browse(true)}
          onClick={() => browse(true)}
          aria-expanded={browsing}
          onChange={(e) => {
            search(e.target.value);
            browse(true);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              search("");
              browse(false);
            }
            if (e.key === "Enter" && matches.length === 1) visit(matches[0].id);
          }}
        />
        <Link href={mine ? focusUrl(focus.id) : "/world?me"}>{mine ? "Show entities" : "My connections"}</Link>
        <div className="km-legend">
          <span data-tone="fact">Observed</span>
          {!mine && graph.edges.length > 0 && (
            <button type="button" className="km-filter" data-tone="model" aria-pressed={models}
              onClick={() => showModels(!models)} title="Show or hide assumed relationships">
              Model links
            </button>
          )}
          <span data-tone="run">Decision</span>
        </div>
        {browsing && (
          <div className="km-results">
            {!matches.length && <span>No matches in World</span>}
            {matches.slice(0, 25).map((n) => (
              <button key={n.id} aria-label={"Show " + n.label}
                onMouseDown={(e) => e.preventDefault()} onClick={() => visit(n.id)}>
                {n.label} <small>{n.kind}</small>
              </button>
            ))}
            {matches.length > 25 && <small>Showing 25 of {matches.length}. Narrow your search.</small>}
          </div>
        )}
      </div>
      {mine ? <MyConnections graph={graph} /> : (
        <Neighbourhood models={models} key={focus.id} focus={focus} visit={visit} focusPin={requested !== null && !browsing} />
      )}
      {!mine && models && graph.edges.length > 0 && (
        <div className="relation-list km-links">
          {graph.edges.map((e, i) => {
            const a = graph.nodes.find((n) => n.id === e.from),
              b = graph.nodes.find((n) => n.id === e.to);
            return (
              a &&
              b && (
                <span key={i}>
                  <Link href={cardUrl(a)}>{a.label}</Link> → <Link href={cardUrl(b)}>{b.label}</Link> · {e.label}
                </span>
              )
            );
          })}
        </div>
      )}
    </div>
  );
}

type Tone = "fact" | "model" | "run" | "entity";
type Pin = {
  id: string;
  tone: Tone;
  title: string;
  label: string;
  body: ReactNode;
  x: number;
  y: number;
  parent?: string;
  relation?: string;
  symbol: string;
  caption?: string;
  compact?: string;
  provenance?: string;
};

// "You" is a view of your exchanges, never a synthetic contact or a
// causal relationship. Prefix contact IDs so they cannot collide with map pins.
function MyConnections({ graph }: { graph: Graph }) {
  const [selection, select] = useState("focus");
  const people = new Map(graph.nodes.filter((n) => n.kind === "person").map((n) => [n.id, n]));
  const contacts = (graph.activity ?? [])
    .filter((a) => people.has(a.id) && a.sent + a.received > 0)
    .sort((a, b) => b.sent + b.received - a.sent - a.received);
  const positions = [
    [17, 46],
    [81, 46],
    [46, 13],
    [47, 81],
    [16, 15],
    [83, 15],
    [16, 80],
    [83, 80],
  ];
  const pins: Pin[] = [
    {
      id: "focus",
      tone: "entity",
      title: "Your activity",
      label: "You",
      x: 49,
      y: 47,
      symbol: "●",
      body: (
        <>
          <h3>Your conversations</h3>
          <p>
            {contacts.length
              ? "Choose someone to see the messages you exchanged, then open their card for the original words."
              : "No matched conversations yet. Check the sender and recipients in Sources and review suggested contacts in World."}
          </p>
          <small>All visible messages for matched contacts. Counts alone cannot show closeness or influence.</small>
          <p>
            <Link href="/today">See my next step</Link>
          </p>
        </>
      ),
    },
  ];
  for (const [i, a] of contacts.slice(0, positions.length).entries()) {
    const person = people.get(a.id)!;
    const [x, y] = positions[i];
    const name = shortLabel(person.label);
    pins.push({
      id: "contact:" + a.id,
      tone: "fact",
      title: "Messages",
      label: name,
      x,
      y,
      symbol: "✉",
      relation: i < 2 ? (a.sent && a.received ? "Exchanged" : a.sent ? "Sent" : "Received") : undefined,
      body: (
        <>
          <h3>{person.label}</h3>
          <p>
            {a.sent} sent · {a.received} received
          </p>
          <div className="my-exchange" aria-hidden="true">
            <i style={{ width: (100 * a.sent) / (a.sent + a.received) + "%" }} />
          </div>
          <p>Includes only messages matched to this contact. Missing threads can change these counts.</p>
          <Link href={cardUrl(person)}>Open {name}’s card ↗</Link>
        </>
      ),
    });
  }
  const current = pins.find((p) => p.id === selection) ?? pins[0];
  return (
    <div className="km-workspace">
      <div className="km-board">
        <MapDiagram pins={pins} active={current} choose={select} />
        <div className="km-guide">
          <span>
            {pins.length - 1} of {contacts.length} contacts · Most messages first
          </span>
        </div>
      </div>
      <section className="km-detail" aria-label="Selected context" aria-live="polite" data-tone={current.tone}>
        <small className="km-kicker">{current.title}</small>
        {current.body}
      </section>
    </div>
  );
}

type Connection = Overview["links"][number];
const linkKey = (link: Connection) => JSON.stringify([link.id, link.label, link.incoming, link.observed]);

function Neighbourhood({ focus, visit, focusPin, models }: {
  focus: GraphNode; visit: (id: string) => void; focusPin: boolean; models: boolean;
}) {
  const board = useRef<HTMLDivElement>(null);
  const state = useView<EntityView>("entity", focus.id);
  const [selection, select] = useState("focus");
  const [walking, walk] = useState(false);
  if (state.status === "loading") return <p role="status">Loading context…</p>;
  if (state.status === "failed") return <p role="alert">{state.error}</p>;
  const v = state.view,
    o = v.overview;
  if (!o) return <Link href={cardUrl(focus)}>Open {focus.label}</Link>;
  const person = shortLabel(focus.label);
  const links = o.links.filter(l => models || l.observed);
  // Keep the first landmark fixed. A selection outside the two slots takes the second one.
  const visibleLinks = links.slice(0, 2);
  const picked = links.find(l => linkKey(l) === selection);
  if (picked && !visibleLinks.includes(picked)) visibleLinks[1] = picked;
  const modelPart = (m: EntityView["modelled"][number], i: number) => (
    <div className="km-meta" key={i}>
      {m.part === "people/replied" ? "Reply model" : m.part} · {m.grounding}
    </div>
  );
  const connections = links.length > 2 && (
    <details className="km-index">
      <summary>All {links.length} connections</summary>
      {links.map(l => (
        <button type="button" key={linkKey(l)} onClick={() => {
          walk(false);
          select(linkKey(l));
          requestAnimationFrame(() => board.current?.querySelector<HTMLButtonElement>('.km-pin[aria-pressed=true]')?.focus());
        }}>
          <b>{l.name}</b> · {l.observed ? "Shared evidence" : "Model assumption"} · {l.label}
        </button>
      ))}
    </details>
  );
  const beliefs = v.panels.beliefs.status === "ready" ? v.panels.beliefs.data.rows : [];
  const records = [...o.recent].reverse();
  const pins: Pin[] = [];
  const recordTitle = (r: Overview["recent"][number]) =>
    ["Received", "Sent"].includes(r.direction) ? r.direction + " message" : r.direction;
  const pinsForRecords = records.slice(-2);
  for (const [i, r] of pinsForRecords.entries()) {
    const label = recordTitle(r);
    pins.push({
      id: "record" + i,
      tone: "fact",
      title: label,
      compact: r.direction === "Transcript" ? "Turn " + (i + 1) : r.direction,
      label: r.direction === "Transcript" ? "Turn " + (i + 1) : label,
      x: 17,
      y: pinsForRecords.length === 1 ? 48 : i ? 76 : 20,
      symbol: r.direction === "Sent" ? "↗" : "↙",
      relation: r.direction === "Sent" ? "to" : r.direction === "Received" ? "from" : "speaker",
      body: (
        <>
          <h3>{r.title || label}</h3>
          <small>
            {r.direction === "Transcript" && "Imported "}
            {stamp(r.at)}
          </small>
          <blockquote>{r.body || "No text in this record."}</blockquote>
          <p>
            {r.source} · {label}
          </p>
          {records.length > 2 && (
            <details>
              <summary>Earlier excerpts</summary>
              {records.slice(0, -2).map((row, n) => (
                <p key={n}>
                  {stamp(row.at)} · {row.source}
                  <br />
                  {row.body || row.title}
                </p>
              ))}
            </details>
          )}
        </>
      ),
    });
  }
  if (pinsForRecords.length === 2 && pinsForRecords[0].source && pinsForRecords[0].source === pinsForRecords[1].source) {
    pins.push({
      id: "source",
      tone: "fact",
      title: "Source",
      compact: "Source",
      label: pinsForRecords[0].source,
      x: 12,
      y: 48,
      symbol: "≡",
      parent: "record0",
      body: (
        <>
          <h3>{pinsForRecords[0].source}</h3>
          <p>Two recent excerpts for {person} came from this source.</p>
          {pinsForRecords.map((r, i) => (
            <p key={i}>
              {stamp(r.at)} · {recordTitle(r)}
            </p>
          ))}
          <Link href="/sources">Open source scope</Link>
        </>
      ),
    });
  }
  pins.push({
    id: "focus",
    tone: "entity",
    title: focus.kind,
    label: person,
    x: 48,
    y: 48,
    symbol: "◆",
    body: (
      <>
        <h3>{person}</h3>
        {person !== focus.label && <small>{focus.label}</small>}
        <div className="km-meta">
          {o.last ? "Last record · " + o.last : "No dated activity in this overview"}
        </div>
        {connections}
        {o.topics.map((t) => (
          <p key={t.name}>
            <b>{t.name}</b> · {t.count}
          </p>
        ))}
        {o.sent + o.received > 0 && (
          <p>
            {o.sent} sent · {o.received} received
          </p>
        )}
        {o.turns > 0 && <p>{o.turns} turns in this transcript</p>}
        {o.meetings > 0 && <p>{o.meetings} calendar events</p>}
        {o.recent[0]?.body && (
          <blockquote>
            {o.recent[0].body}
            <small>
              {o.recent[0].source} · {o.recent[0].at.slice(0, 10)}
            </small>
          </blockquote>
        )}
        {!o.recent.length && <p>{v.summary}</p>}
        {v.modelled.slice(0, 2).map(modelPart)}
        {v.modelled.length > 2 && (
          <details>
            <summary>{v.modelled.length - 2} more model {v.modelled.length === 3 ? "part" : "parts"}</summary>
            {v.modelled.slice(2).map(modelPart)}
          </details>
        )}
      </>
    ),
  });
  if (beliefs.length) {
    const b = beliefs[0];
    pins.push({
      id: "belief",
      title: "Statement",
      caption: b.evidence === "Your statement" ? "Your statement" : "Model claim",
      tone: "model",
      label: b.then,
      x: 48,
      y: 14,
      relation: "claim",
      symbol: "?",
      body: (
        <>
          <h3>{beliefs.every(row => row.evidence === "Your statement") ? "What you told Rehearsal" : "Claims and evidence"}</h3>
          {beliefs.map((row, i) => (
            <div className="km-claim" key={row.id ?? i}>
              <small>
                {row.lastSeen} · {row.evidence}
              </small>
              <p>
                {row.when} → <b>{row.then}</b>
              </p>
              <span>
                {row.state.text} · {Math.round(100 * row.confidence)}% confidence
              </span>
              {row.citations?.map((text, n) => <blockquote key={n}>{text}</blockquote>)}
            </div>
          ))}
          {v.panels.changes.status === "ready" && v.panels.changes.data.items.length > 0 && (
            <details>
              <summary>Change history</summary>
              {v.panels.changes.data.items.map((change, i) => (
                <p key={i}>
                  {change.title}
                  <br />
                  {change.detail?.map((t) => (typeof t === "string" ? t : t.quote)).join(" ")}
                </p>
              ))}
            </details>
          )}
        </>
      ),
    });
  }
  const linkBody = (l: Overview["links"][number]) => (
    <div className="km-claim">
      <h3>
        {l.incoming ? shortLabel(l.name) : person} {l.observed ? "↔" : "→"} {l.incoming ? person : shortLabel(l.name)}
      </h3>
      <p>{l.label}</p>
      {l.since && <small>Modelled since {stamp(l.since)}</small>}
      <p>
        {l.observed
          ? "Both appear in the same evidence. No influence is implied."
          : "Model assumption. Direction and strength were confirmed in World. This link alone cannot predict an outcome."}
      </p>
      <button className="btn" onClick={() => visit(l.id)}>
        Show {shortLabel(l.name)}
      </button>
    </div>
  );
  // Keep a stable overview even when many people attend one meeting. Every
  // neighbour remains reachable from the selected link's list.
  visibleLinks.forEach((l, i) => {
    pins.push({
      id: linkKey(l),
      provenance: l.observed
        ? "Observed together · " + l.label + ". No influence is implied."
        : "Model assumption · " + l.label + (l.since ? " · since " + stamp(l.since) : ""),
      tone: l.observed ? "fact" : "model",
      title: l.label.split(" · ")[0],
      label: shortLabel(l.name),
      x: i ? 48 : 82,
      y: i ? 83 : 18,
      relation: l.observed ? "shared" : l.label.split(" · ")[0],
      symbol: l.observed ? "↔" : l.incoming ? "←" : "→",
      body: (
        <>
          {linkBody(l)}
          {connections}
        </>
      ),
    });
  });
  if (links.length < 2 && o.topics.length)
    pins.push({
      id: "topic",
      tone: "fact",
      title: "Topic",
      compact: "Topic",
      label: o.topics[0].name,
      x: 48,
      y: 83,
      relation: "topic",
      symbol: "#",
      body: (
        <>
          <h3>Subjects in the records</h3>
          {o.topics.map((t) => (
            <p key={t.name}>
              {t.name} · {t.count}
            </p>
          ))}
          <p>These are message subjects and event titles. Matching words alone never confirm a project link.</p>
        </>
      ),
    });
  if (o.decision && served("compare")) {
    const d = o.decision;
    pins.push({
      id: "decision",
      tone: "run",
      title: "Decision",
      caption: "Open question",
      compact: "Decision",
      label: d.text,
      x: 86,
      y: 48,
      relation: "about",
      symbol: "◇",
      body: <Decision decision={d} />,
    });
    if (d.simulated && !o.recorded)
      pins.push({
        id: "result",
        tone: "run",
        title: "Outcome",
        compact: "Results",
        label: "Simulated results",
        x: 82,
        y: 80,
        parent: "decision",
        symbol: "▥",
        body: <Decision decision={d} results />,
      });
  }
  if (o.recorded) {
    const entry = o.recorded;
    pins.push({
      id: "ledger",
      title: "Recorded choice",
      caption: "Recorded choice",
      compact: "Ledger",
      tone: "run",
      label: entry.choice,
      x: 82,
      y: 80,
      symbol: "✓",
      body: (
        <>
          <h3>{entry.text}</h3>
          <small>{stamp(entry.at)}</small>
          <p>Recorded choice · {entry.choice}</p>
          <p>Check the Ledger for the outcome and any corrections.</p>
          <Link href="/ledger">Open Ledger</Link>
        </>
      ),
    });
  }
  const selected = pins.find((p) => p.id === selection) ?? pins.find((p) => p.id === "focus")!;
  const index = pins.indexOf(selected);
  const shared = links.filter((l) => l.observed);
  return (
    <>
      <div className="km-workspace">
        <div className="km-board" ref={board}>
          <MapDiagram
            pins={pins}
            active={selected}
            focusPin={focusPin}
            choose={(id) => {
              select(id);
              walk(false);
            }}
          />
          <div className="km-guide">
            {walking ? (
              <>
                <button className="btn" disabled={index === 0} onClick={() => select(pins[index - 1].id)}>
                  Previous
                </button>
                <span>
                  {index + 1} / {pins.length}
                </span>
                {index + 1 < pins.length ? (
                  <button className="btn" onClick={() => select(pins[index + 1].id)}>
                    Next step →
                  </button>
                ) : (
                  <button
                    className="btn"
                    onClick={() => {
                      walk(false);
                      select("focus");
                    }}
                  >
                    Finish
                  </button>
                )}
              </>
            ) : (
              <>
                <span>
                  {pins.length} nodes · {person}
                  {links.length > 2 && " · " + visibleLinks.length + " of " + links.length + " connections"}
                  {!models && o.links.length > links.length && " · " + (o.links.length - links.length) + " hidden"}
                </span>
                {pins.length > 1 && (
                  <button
                    className="btn"
                    onClick={() => {
                      walk(true);
                      select(pins[0].id);
                    }}
                  >
                    Walk through →
                  </button>
                )}
              </>
            )}
          </div>
        </div>
        <section key={selected.id} className="km-detail" aria-label="Selected context" aria-live="polite" data-tone={selected.tone}>
          <small className="km-kicker">{selected.title}</small>
          {selected.body}
          <Link className="km-open" data-scored={String(focus.scored)} href={cardUrl(focus)}>
            Open {person}’s card ↗ · <span>{focus.scored ? "scored or exact" : "assumed"}</span>
          </Link>
        </section>
      </div>
      {shared.length > 0 && (
        <div role="group" aria-label="Shared evidence" className="km-links">
          {shared.slice(0, 6).map((l) => (
            <span key={l.id}>
              {person} ↔ <Link href={"/world/" + l.kind + "/" + encodeURIComponent(l.id)}>{shortLabel(l.name)}</Link> · {l.label}
            </span>
          ))}
          {shared.length > 6 && <small>6 of {shared.length} shared links · Select {person} for all connections.</small>}
        </div>
      )}
    </>
  );
}

const pendingComparison = (v:Comparison) => !!v.job && ["running","pending","queued"].includes(v.progress?.state ?? "running");

function Decision({ decision, results = false }: { decision: NonNullable<Overview["decision"]>; results?: boolean }) {
  const { data: v, vs } = useRemote<Comparison>("/view/compare/" + encodeURIComponent(decision.id), true, pendingComparison);
  const shown = v?.shown;
  const seed = shown?.choices.find((c) => c.seeds_done.length)?.seeds_done[0];
  return (
    <>
      <h3>{results ? "Simulation uncertainty" : decision.text}</h3>
      <small>{stamp(decision.at)}</small>
      {vs.status === "failed" && <p role="alert">{vs.error}</p>}
      {v?.withheld && <p>{v.withheld}</p>}
      {shown && (
        <>
          <p>{sentence(v?.questionText?.[shown.lead.question] ?? shown.lead.question)} · {sentence(shown.lead.outcome)}</p>
          {shown.choices.map((c) => (
            <div className="km-outcome" key={c.choice}>
              <span>{sentence(v?.choices.find((row) => row.choice === c.choice)?.about ?? c.choice)}</span>
              <b>{c.done ? percent(c.lead.share) + "%" : "…"}</b>
              <div>
                <i style={{ width: 100 * c.lead.share + "%" }} />
              </div>
              {c.done > 0 && (
                <small>
                  {shown.anchor?.scored ? "Adjusted share of runs" : "Share of runs"} ·{" "}
                  {[...new Set(v?.basis?.classes ?? [])].join(", ") || "simulation"} ·{" "}
                  80% interval · {percent(c.lead.low)}–{percent(c.lead.high)}%
                </small>
              )}
            </div>
          ))}
        </>
      )}
      {v?.progress && (
        <p>
          {v.progress.runs.done.toLocaleString("en")} runs · {v.progress.state}
        </p>
      )}
      {!results && v?.verdict?.shown === "held_back" && <p>Recommendation held back · {v.verdict.why}</p>}
      {results && seed !== undefined && v?.job && (
        <p>
          <Link href={"/s/" + encodeURIComponent(v.id) + "/runs/" + seed + "?job=" + encodeURIComponent(v.job)}>
            Open a run
          </Link>
        </p>
      )}
      {v?.note && !shown && <p>{v.note}</p>}
      <Link className="btn btn-p" href={"/s/" + encodeURIComponent(decision.id)}>
        Compare choices
      </Link>
    </>
  );
}

function MapDiagram({ pins, active, choose, focusPin = false }: {
  pins: Pin[];
  active: Pin;
  choose: (id: string) => void;
  focusPin?: boolean;
}) {
  const edges = pins
    .filter((p) => p.id !== "focus")
    .map((child) => ({ child, parent: pins.find((p) => p.id === (child.parent ?? "focus"))! }));
  const source = pins.find((p) => p.id === "source");
  const reply = pins.find((p) => p.id === "record1");
  if (source && reply) edges.push({ child: reply, parent: source });
  return (
    <div className="km-plane" role="group" aria-label="Evidence and connections">
      <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        {edges.map(({ child: c, parent: p }) => (
          <line
            key={c.id + p.id}
            x1={p.x}
            y1={p.y}
            x2={c.x}
            y2={c.y}
            data-tone={c.tone}
            data-active={active === c || active === p}
            vectorEffect="non-scaling-stroke"
          />
        ))}
      </svg>
      {pins
        .filter((p) => p.relation && Math.abs(p.x - 48) > 12)
        .map((p) => (
          <button
            type="button"
            key={"edge" + p.id}
            className="km-edge"
            title={p.provenance}
            aria-description={p.provenance}
            aria-label={"Show " + p.relation + " · " + p.label}
            onClick={() => choose(p.id)}
            style={{ left: (48 + p.x) / 2 + "%", top: (48 + p.y) / 2 + "%" }}
          >
            {p.relation}
          </button>
        ))}
      {pins.map((p) => (
        <button
          type="button"
          key={p.id}
          className="km-pin"
          title={p.provenance}
          aria-description={p.provenance}
          autoFocus={p.id === "focus" && focusPin}
          style={{ left: p.x + "%", top: p.y + "%" }}
          data-tone={p.tone}
          aria-label={p.title + " · " + p.label}
          aria-pressed={active === p}
          onClick={() => choose(p.id)}
        >
          <span className="km-dot" aria-hidden="true">
            {p.id === "focus" && p.title === "Your activity" ? (
              <Pixel icon="you" />
            ) : p.id === "focus" && p.title === "person" ? (
              <Pixel icon="person" />
            ) : (
              p.symbol
            )}
          </span>
          <span className="km-label" title={p.label}>
            <span>{p.caption ?? p.label}</span>
            <span>{p.compact ?? p.caption ?? p.label}</span>
          </span>
        </button>
      ))}
    </div>
  );
}
