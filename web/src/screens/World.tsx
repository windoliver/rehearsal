import { SuggestIdentifier } from "./RecordIdentifiers";
import { KnowledgeMap } from "./KnowledgeMap";
import { quietLabel } from "./EntityDetails";
import { shortLabel } from "./Connections";
import { AboutLink, Legend, LinkFilters, useDrawn, type Drawn } from "./links";
import { Methods } from "./decision/Library";
import type { Found, FoundLead, Graph, Panel as PanelState, Proposal, WorldView } from "../view";
import { useEffect, useState, type KeyboardEvent } from "react";
import { AddPack } from "./AddPack";
import { CHOICES, Interview, useIntake, type Start } from "./intake";
import { DraftedThings, Statuses } from "./Drafted";
import { Leads, useLook } from "./Leads";
import { Link } from "../app/Link";
import { navigate } from "../app/router";
import { isLive, pick, served, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Buttons, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { GroundingBadge, StateBadge, TierBadge } from "../parts/Badge";
import { ItemList } from "../parts/Lists";

const NW = 130, PX = 45;

/** The links you confirmed. */
const confirmed = (g: Graph) => g.links.filter((l) => l.known === "confirmed");
/** The links you stated, drafts too. The grid draws no pair that was only seen together. */
const stated = (g: Graph) => g.links.filter((l) => l.known !== "observed");

/** Use the existing grid slots, placing connected nodes in edge order.
 * Keep shared endpoints once and fill the remaining slots with isolated nodes. */
export function layoutGraph(g: Graph, narrow: boolean) {
  const byId = new Map(g.nodes.map((node) => [node.id, node]));
  const order = new Set(confirmed(g).flatMap(({ from, to }) => [from, to]));
  for (const id of byId.keys()) order.add(id);
  return [...order].filter((id) => byId.has(id)).map((id, index) => {
    const { row, col } = g.nodes[index];
    return { ...byId.get(id)!, row: narrow ? col : row, col: narrow ? row : col };
  });
}

/** Entities on a grid, joined by labelled arrows. Assumed entities are dashed, not only coloured. */
function WorldGraph({ g }: { g: Graph }) {
  const live = isLive();
  // Keep both ends of a first link readable on a phone, without scaling the text down.
  const [narrow, setNarrow] = useState(false);
  useEffect(() => {
    const phone = matchMedia("(max-width: 520px)");
    const update = () => setNarrow(phone.matches);
    update();
    phone.addEventListener("change", update);
    return () => phone.removeEventListener("change", update);
  }, []);
  // A hidden link keeps its place, so a filter never moves what is still drawn.
  const links = stated(g);
  const shown = links.filter((l) => l.drawn);
  const [chosen, choose] = useState<string>();
  const nodes = live ? layoutGraph(g, narrow) : g.nodes;
  const NH = nodes.some((n) => n.state === "quiet") ? 54 : 40;
  // The height of a box grows evenly with its score, up to twice as high (#167). A row is
  // as high as the highest, and each box stands in its middle.
  const high = (n: Graph["nodes"][number]) => Math.round(NH * (1 + n.score / 100));
  const row = Math.max(...nodes.map(high));
  const DX = live ? 235 : 200;
  const DY = (live ? 112 : 85) + row - NH;
  const PY = live && links.length ? 51 : 20;
  const cols = Math.max(...nodes.map((n) => n.col)) + 1;
  const rowsN = Math.max(...nodes.map((n) => n.row)) + 1;
  const W = PX * 2 + DX * (cols - 1) + NW, H = PY * 2 + DY * (rowsN - 1) + row;
  const at = new Map(nodes.map((n) => [n.id, { x: PX + n.col * DX, y: PY + n.row * DY + (row - high(n)) / 2, h: high(n), n }]));
  const linkId = (l: Graph["links"][number]) => [l.known, l.from, l.kind, l.to, l.since].join(" ");
  const open = live ? shown.find((l) => linkId(l) === chosen) : undefined;
  const ends = open && { from: at.get(open.from)?.n, to: at.get(open.to)?.n };
  return (
    <>
    {live && links.length > 0 && <div className="km-search">
      <LinkFilters graph={g} />
      <Legend drawn={[...nodes.map((n): Drawn => (n.scored ? "scored" : "unscored")), ...shown.map((l) => l.known)]} />
    </div>}
    <div className="wg-scroll" tabIndex={0} role="region" aria-label="Entities and relations">
      <svg className="wg" style={live ? { width: W, minWidth: W, margin: "auto" } : undefined} viewBox={`0 0 ${W} ${H}`} role={live ? "group" : "img"} aria-label={g.description}>
        <defs>
          <marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path className="wa" d="M0 0L10 5L0 10z" />
          </marker>
        </defs>
        {links.map((e, index) => {
          const a = at.get(e.from), b = at.get(e.to);
          if (!a || !b || !e.drawn) return null;
          let d: string, lx: number, ly: number, anchor: "start" | "middle";
          const vertical = live && a.n.col === b.n.col && Math.abs(a.n.row - b.n.row) > 1;
          if (vertical) {
            // Leave the intervening cards clear on a phone.
            const x = a.x - 20 - (index % 2) * 10;
            const y1 = a.y + a.h / 2, y2 = b.y + b.h / 2;
            d = `M${a.x} ${y1}H${x}V${y2}H${b.x - 2}`;
            [lx, ly, anchor] = [x - 5, (y1 + y2) / 2, "middle"];
          } else if (live && a.n.row === b.n.row && Math.abs(a.n.col - b.n.col) > 1) {
            // Route a long edge above the intervening nodes.
            const y = PY + a.n.row * DY - 21 - (index % 2) * 12;
            const x1 = a.x + NW / 2, x2 = b.x + NW / 2;
            d = `M${x1} ${a.y}V${y}H${x2}V${b.y - 2}`;
            [lx, ly, anchor] = [(x1 + x2) / 2, y - 6, "middle"];
          } else if (a.n.row === b.n.row) {
            const right = b.x > a.x;
            const x1 = right ? a.x + NW : a.x, x2 = right ? b.x - 2 : b.x + NW + 2, y = a.y + a.h / 2;
            d = `M${x1} ${y}H${x2}`;
            [lx, ly, anchor] = [(x1 + x2) / 2, y - 6, "middle"];
          } else if (a.n.col === b.n.col) {
            const down = b.y > a.y;
            const y1 = down ? a.y + a.h : a.y, y2 = down ? b.y - 2 : b.y + b.h + 2, x = a.x + NW / 2;
            d = `M${x} ${y1}V${y2}`;
            [lx, ly, anchor] = [x + 8, (y1 + y2) / 2 + 4, "start"];
          } else {
            const down = b.y > a.y;
            const x1 = a.x + NW / 2, y1 = down ? a.y + a.h : a.y, x2 = b.x + NW / 2, y2 = down ? b.y - 2 : b.y + b.h + 2;
            d = `M${x1} ${y1}L${x2} ${y2}`;
            [lx, ly, anchor] = [(x1 + x2) / 2 + 8, (y1 + y2) / 2, "start"];
          }
          const label = live ? e.kind : e.label;
          const pick = () => choose(chosen === linkId(e) ? undefined : linkId(e));
          return (
            <g key={`${e.from}-${e.to}-${index}`} data-known={e.known} {...(live && {
              role: "button",
              tabIndex: 0,
              "aria-label": `${a.n.name} → ${b.n.name} · ${e.label}${e.known === "assumed" ? " · assumed, not confirmed" : ""}`,
              "aria-pressed": chosen === linkId(e),
              onClick: pick,
              onKeyDown: (key: KeyboardEvent) => {
                if (key.key !== "Enter" && key.key !== " ") return;
                key.preventDefault();
                pick();
              },
            })}>
              {live && <path className="we-hit" d={d} />}
              <path className="we" d={d} markerEnd="url(#arrow)" />
              <text className="wl" x={lx} y={ly} textAnchor={anchor} transform={vertical ? `rotate(-90 ${lx} ${ly})` : undefined}>
                {live && label.length > 14 ? label.slice(0, 13) + "…" : label}
              </text>
            </g>
          );
        })}
        {[...at.values()].map(({ x, y, h, n }) => (
          <a key={n.id} href={live ? `/world/${n.kind}/${n.id}` : undefined} aria-label={live ? n.name : undefined} aria-description={quietLabel(n)}>
          {live && <title>{n.name} · {n.kind}</title>}
          <g data-node={n.id} data-scored={String(n.scored)} data-quiet={n.state === "quiet" || undefined}>
            <rect className={`wn${n.you ? " wn-a" : ""}${n.scored ? "" : " wn-d"}`} x={x} y={y} width={NW} height={h} rx={6} />
            <text className="wt" x={x + NW / 2} y={y + (h - NH) / 2 + 18} textAnchor="middle">
              {live && n.name.length > 18 ? n.name.slice(0, 17) + "…" : n.name}
            </text>
            <text className="wk" x={x + NW / 2} y={y + (h - NH) / 2 + 32} textAnchor="middle">
              {live && n.kind.length > 10 && !n.scored ? `${n.kind.slice(0, 9)}… · assumed` : n.scored ? n.kind : `${n.kind} · assumed`}
            </text>
            {n.state === "quiet" && <text className="wk" x={x + NW / 2} y={y + (h - NH) / 2 + 46} textAnchor="middle">{quietLabel(n)}</text>}
          </g>
          </a>
        ))}
      </svg>
    </div>
      {open && ends?.from && ends.to && <div className="km-detail" data-link-details>
        <AboutLink key={linkId(open)} l={{ ...open, relation: open.kind }} from={ends.from} to={ends.to} behind />
      </div>}
      {live && shown.length > 0 && <div className="src relation-list">{shown.map((e, index) => {
        const a = at.get(e.from)?.n, b = at.get(e.to)?.n;
        return a && b && <div key={index}>
          <Link href={`/world/${a.kind}/${a.id}`}>{a.name}</Link> → <Link href={`/world/${b.kind}/${b.id}`}>{b.name}</Link> · {e.label}
          {e.known === "assumed" && " · assumed, not confirmed"}
        </div>;
      })}</div>}
    </>
  );
}

type Decide = (item: Proposal, label: string) => void;

function ProposalRow({ it, decide, look }: { it: Proposal; decide?: Decide; look: boolean }) {
  const { button, behind } = useLook(it.id ?? "", it.name);
  return (
    <div>
      <span>
        <b>{shortLabel(it.name)}</b>
        {it.kind && ` · ${it.kind === "people/person" ? "person" : it.kind}`}
        {it.identifier && !it.identifier.startsWith("transcript-") && it.identifier !== shortLabel(it.name) && <small>{it.identifier}</small>}
        <small>{[it.detail, ...(it.sources ?? [])].join(" · ")}</small>
      </span>
      {!decide ? (look && button) : it.badge ? <StateBadge badge={it.badge} /> : it.actions && it.id ? (
        <span className="actions">{look && button}{it.actions.map((label) => <button key={label} type="button" className={label === "Add" ? "btn btn-p" : "btn btn-s"} onClick={() => decide(it, label)}>{label}</button>)}</span>
      ) : it.actions ? <Buttons labels={it.actions} /> : null}
      {behind}
    </div>
  );
}

/** `look`: a row opens the records behind it. */
function Proposals({ items, decide, look = false }: { items: Proposal[]; decide?: Decide; look?: boolean }) {
  return (
    <div className="prop">
      {items.map((it) => <ProposalRow key={it.id ?? it.name} it={it} decide={decide} look={look} />)}
    </div>
  );
}

function ProposalGroup({ kind, items, decide, act, busy }: {
  kind: string;
  items: Proposal[];
  decide: Decide;
} & Pick<ReturnType<typeof useIntake>, "act" | "busy">) {
  const [decision, review] = useState<"add" | "ignore" | null>(null);
  if (items.length < 2 || !items.every((item) => item.review)) return <Proposals items={items} decide={decide} look />;
  const label = items.length + (kind === "people/person" ? " people" : " proposals · " + kind);
  if (decision) return (
    <section className="proposal-group proposal-review" aria-label={"Review " + label}>
      <h3 className="ai-h">{decision === "add" ? "Add " : "Ignore "}{label}?</h3>
      <Proposals items={items} look />
      <div className="actions">
        <button type="button" className="btn btn-p" disabled={busy}
          onClick={() => void act("review", { decision, kind, reviews: items.map((item) => item.review) })}>
          {decision === "add" ? "Confirm add" : "Confirm ignore"}
        </button>
        <button type="button" className="btn" disabled={busy} onClick={() => review(null)}>Cancel</button>
      </div>
    </section>
  );
  return (
    <section className="proposal-group" aria-label={label}>
      <div className="actions">
        <h3 className="ai-h">{label}</h3>
        <button type="button" className="btn btn-s" disabled={busy} onClick={() => review("add")}>Add all</button>
        <button type="button" className="btn btn-s" disabled={busy} onClick={() => review("ignore")}>Ignore all</button>
      </div>
      <Proposals items={items} decide={decide} look />
    </section>
  );
}

function byKind(items: Proposal[]) {
  const groups = new Map<string, Proposal[]>();
  for (const item of items) {
    const kind = item.kind ?? "";
    if (!groups.has(kind)) groups.set(kind, []);
    groups.get(kind)!.push(item);
  }
  return [...groups];
}

const leadsOf = (d: Found) => Object.values(d.leads).reduce((n, list) => n + list.total, 0);
const foundIn = (d: Found) => d.items.length + (d.held?.length ?? 0) + d.merges.length + d.unclassified.length + (d.identifiers?.length ?? 0) + (d.things?.length ?? 0) + (d.statuses?.length ?? 0) + leadsOf(d);

export function World({ which }: { which: string }) {
  const live = isLive();
  const add = live && served("today") ? new URLSearchParams(location.search).get("add") : null;
  const guided = add === "person";
  const { act, busy, notice } = useIntake();
  const [entry, setStart] = useState<Start | undefined>(() => {
    if (add === "hypothesis") return { mode: "thing", kind: "hypothesis" };
    if (add === "person" || add === "kind" || add === "thing" || add === "link") return { mode: add };
  });
  const [settings, showSettings] = useState(false);
  function open(s?: Start) {
    setStart(s);
    if (s) requestAnimationFrame(() => document.querySelector('[data-panel="world.intake"]')?.scrollIntoView({ block: "nearest" }));
  }
  function decide(item: Proposal, label: string) {
    if (label === "Define a kind") return open({ id: item.id, name: item.name });
    if (CHOICES[label]) return void act("settle", { id: item.id, choice: CHOICES[label] });
    const action = label === "Add" || label === "Add as team" ? "confirm" : label === "Merge" ? "merge" : label === "Undo merge" ? "undo" : "ignore";
    void act(action, { id: item.id });
  }
  const drawn = useDrawn();
  const vs = useView<WorldView>("world", undefined, which, live ? drawn : undefined);
  const p = <T,>(f: (v: WorldView) => PanelState<T>) => pick(vs, f);
  const graph = p((v) => v.panels.graph);
  const kinds = p((v) => v.panels.kinds);
  // The interactive map can trace a simulation for any modelled kind.
  // Keep the all-entities overview for simple sets of unmodelled cards.
  const hasBehaviour = kinds.status === "ready" && kinds.data.items.some(
    (kind) => kind.count > 0 && kind.modelled.some((part) => part.detail),
  );
  const links = graph.status === "ready" ? confirmed(graph.data).length : 0;
  const summary = live && graph.status === "ready"
    ? [`${graph.data.nodes.length} confirmed`,
       links > 0 && `${links} modelled ${links === 1 ? "link" : "links"}`,
       "Shared records show who appeared together."].filter(Boolean).join(" · ")
    : vs.status === "ready" ? vs.view.summary : "";
  const intake = p((v) => v.panels.intake);
  // Reloading after "Save draft" must return to review, never create a duplicate.
  const reviewing = intake.status === "ready" && intake.data.pending?.some((d) => d.input.mode === "person");
  const start = entry?.mode === "person" && reviewing ? undefined : entry;
  const interview = (
    <Panel id="world.intake" title={guided ? "Add a person" : "Intake"} note="Drafts stay out of forecasts" panel={intake} isEmpty={() => false} empty="">
      {(d) => <>
        {start && notice}
        <Interview key={start?.draft?.id ?? start?.id ?? start?.lead ?? (start ? "new" : "review")} nodes={graph.status === "ready" ? graph.data.nodes : []}
          kinds={kinds.status === "ready" ? kinds.data.items : []}
          intake={d} start={start} open={open} act={act} busy={busy}
          onConfirmed={(mode) => {
            if (guided && mode === "person") return navigate("/today?describe");
            if (mode === "kind") showSettings(true);
            const panel = mode === "kind" ? "world.kinds" : "world.graph";
            requestAnimationFrame(() => document.querySelector(`[data-panel="${panel}"]`)?.scrollIntoView({ block: "center" }));
          }} />
      </>}
    </Panel>
  );
  const found = p((v) => v.panels.found);
  const hasProposals = found.status !== "ready" || foundIn(found.data) > 0;
  const leading = {
    nodes: graph.status === "ready" ? graph.data.nodes : [],
    busy,
    ignore: (l: FoundLead) => void act("ignore", { id: l.id }),
    draft: ({ id, name, entities }: FoundLead) =>
      open(name ? { mode: "thing", name, lead: id } : { mode: "link", from: entities[0].id, to: entities[1].id, lead: id }),
  };
  const proposals = (
    <Panel id="world.found" title="Found in your records" note={live ? "Review before adding" : "counted, not guessed"} panel={found} isEmpty={(d) => foundIn(d) === 0} empty="Nothing new found in your records.">
      {(d) => {
        const names = live ? byKind(d.items).map(([kind, items]) => (
          // An incoming record that changes the list closes the old review.
          <ProposalGroup key={kind + items.map((item) => item.review).join()} kind={kind} items={items}
            decide={decide} act={act} busy={busy} />
        )) : d.items.length > 0 && <Proposals decide={decide} items={d.items} look />;
        const things = d.things ?? [];
        return (
          <>
            {!!d.statuses?.length && <Statuses statuses={d.statuses} act={act} busy={busy} />}
            {leadsOf(d) + things.length === 0 ? names : <>
              <Leads title="Not in World yet" list={d.leads.not_in_world} others={d.items.length + things.length} {...leading}>
                {things.length > 0 && <DraftedThings things={things} act={act} busy={busy} />}
                {names}
              </Leads>
              <Leads title="Missing link" list={d.leads.missing_link} {...leading} />
              <Leads title="Should talk" list={d.leads.should_talk} {...leading} />
              <Leads title="Much depends on it" list={d.leads.much_depends} {...leading} />
            </>}
            {!!d.held?.length && <>
              {(d.items.length > 0 || leadsOf(d) > 0) && <div className="hr" />}
              <h3 className="ai-h">Held back</h3>
              <Proposals decide={decide} items={d.held} look />
            </>}
            {d.identifiers?.map((suggestion) => (
              <SuggestIdentifier key={suggestion.id} suggestion={suggestion} act={act} busy={busy}
                targets={leading.nodes.filter((n) => d.targets?.[suggestion.field]?.includes(n.id))} />
            ))}
            {d.merges.length > 0 && (
              <>
                <div className="hr" />
                <h3 className="ai-h">The same thing twice?</h3>
                <Proposals decide={decide} items={d.merges} />
              </>
            )}
            {d.unclassified.length > 0 && (
              <>
                <div className="hr" />
                <h3 className="ai-h">Fits no kind</h3>
                <Proposals decide={decide} items={d.unclassified} look />
              </>
            )}
          </>
        );
      }}
    </Panel>
  );
  const packs = (
    <Panel id="world.packs" title="Packs" note="tiers 3 and 4 are earned on your ledger" panel={p((v) => v.panels.packs)} isEmpty={(d) => !live && d.items.length === 0} empty="No pack is installed.">
      {(d) => (
        <>
          <div className="klist">
            {d.items.map((k) => (
              <div key={k.name}>
                <b>
                  {k.name} {k.version && <span>{k.version}</span>}
                </b>
                <small>{k.detail}</small>
                <TierBadge tier={k.tier} name={k.tierName} />
              </div>
            ))}
          </div>
          <div className="hr" />
          {live ? <AddPack /> : <Buttons labels={["Add a pack"]} />}
        </>
      )}
    </Panel>
  );
  if (live && served("today") && new URLSearchParams(location.search).has("methods")) return (
    <Frame vs={vs} title="Methods" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head title="Methods" summary="Review ideas from a guide or article. Each one starts as a proposal."
        actions={<Link href="/world">Back to World</Link>} />
      <Methods />
    </Frame>
  );
  return (
    <Frame vs={vs} title="World" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="World"
        summary={summaryOf(vs.status, () => summary, vs.status === "failed" ? vs.error : undefined)}
        actions={
          <>
            {guided ? <Link className="btn" href="/today">Back to Today</Link> : live ? <>
              {served("today") && <Link href="/world?methods=1">Methods</Link>}
              <button className="btn" type="button" onClick={() => open({})}>Add something</button>
            </> : <>
              <Btn action={{ label: "Open kind files" }} />
              <Btn action={{ label: "Add something", primary: true }} />
            </>}
          </>
        }
      />
      <div className="stack">
        {!start && notice}
        {live && !guided && hasProposals && proposals}
        {live && (guided || start || intake.status !== "ready" || !!intake.data.pending?.length) && interview}
        <Panel id="world.graph" title={live ? "Knowledge map" : "Entities and relations"}
          note={live ? "Select a node to show details" : "solid box: scored or exact · dashed box: assumed, not scored yet"}
          panel={graph} isEmpty={(d) => d.nodes.length === 0}
          empty={live && new URLSearchParams(location.search).has("focus") ? "This card is unavailable." : live && hasProposals ? "Your connections appear here after you add a person." : "No entities yet. Add a source or describe something to add."}>
          {(d) => {
            if (!live || !served("entity")) return <WorldGraph g={d} />;
            const grid = !hasBehaviour && !d.nodes.some((n) => n.totals.records > 0) && !/[?&](focus|ask|me|guides)\b/.test(location.search);
            return <KnowledgeMap graph={d} Grid={grid ? WorldGraph : undefined} />;
          }}
        </Panel>
        {live && !start && !guided && intake.status === "ready" && !intake.data.pending?.length &&
          graph.status === "ready" && graph.data.nodes.length === 0 && !hasProposals && interview}
        {live && <button className="model-toggle" aria-expanded={settings} onClick={() => showSettings(!settings)}>
          {settings ? "▾" : "▸"} Model settings · kinds, packs and methods
        </button>}
        {settings && intake.status === "ready" && <div className="src">Edit YAML in <code>{intake.data.folder}</code>. Reload World to validate your changes.</div>}
        <div className="two" hidden={live && !settings}>
          <div className="stack">
            <Panel id="world.kinds" title="Kinds" note="how each is modelled" panel={kinds} isEmpty={(d) => d.items.length === 0} empty="No kinds yet. A pack or intake adds them.">
              {(d) => (
                <div className="klist">
                  {d.items.map((k) => (
                    <div key={k.name}>
                      <b>
                        {k.name} <span>{k.count}</span>
                      </b>
                      <small className="modelled">
                        {k.modelled.map((m, i) => (
                          <span key={m.part}>
                            {i > 0 && "· "}
                            {m.part}: <GroundingBadge grounding={m.grounding} />
                            {m.detail && ` ${m.detail}`}
                          </span>
                        ))}
                      </small>
                      <StateBadge badge={k.badge} />
                      {k.about && <small>{k.about}</small>}
                      {k.notes?.map((note) => <small key={note} className="hygiene">{note}</small>)}
                      {!!k.attributes?.length && <details className="kind-attributes"><summary>{k.attributes.length} {k.attributes.length === 1 ? "attribute" : "attributes"}</summary>
                        {k.attributes.map((a) => <p key={a.label}><b>{a.label}</b> · {a.value}</p>)}
                      </details>}
                    </div>
                  ))}
                </div>
              )}
            </Panel>
            {!live && proposals}
            {!live && packs}
          </div>
          <div className="stack">
            {!live && <Panel id="world.intake" title="Intake" note="nothing is saved until you confirm" panel={intake} isEmpty={(d) => d.messages.length === 0 && d.draft.length === 0} empty="No intake is open. “Add something” starts one.">
              {(d) => (
                <>
                  <div className="chat">
                    {d.messages.map((m, i) => (
                      <div key={i} className={m.from === "you" ? "msg me" : "msg"}>
                        <div className="meta">
                          <b>{m.from === "you" ? "You" : "Rehearsal"}</b>
                          {m.meta && <span>{m.meta}</span>}
                        </div>
                        <p>{m.text}</p>
                      </div>
                    ))}
                  </div>
                  <dl className="draft" aria-label="Draft">
                    {d.draft.map((r) => (
                      <div key={r.term} style={{ display: "contents" }}>
                        <dt>{r.term}</dt>
                        <dd>
                          {r.term === "behaviour" && r.grounding ? (
                            <>
                              <GroundingBadge grounding={r.grounding} /> {r.value}
                            </>
                          ) : (
                            r.value
                          )}
                          {r.tag && (
                            <>
                              {" "}
                              <span className="tag">{r.tag}</span>
                            </>
                          )}
                          {r.sub && <small>{r.sub}</small>}
                        </dd>
                      </div>
                    ))}
                  </dl>
                  <div className="hr" />
                  <div className="foot-row">
                    <span className="src">{d.footnote}</span>
                    <span className="actions">
                      <Btn action={{ label: "Discard" }} />
                      <Btn action={{ label: "Edit" }} />
                      <Btn action={{ label: "Confirm", primary: true }} />
                    </span>
                  </div>
                </>
              )}
            </Panel>}
            {live && packs}
            {live && served("today") && <Methods />}
            {!live && <Panel id="world.methods" title="Methods" note="background the advisor may draw on" panel={p((v) => v.panels.methods)} isEmpty={(d) => d.items.length === 0 && d.playbook.length === 0} empty="No method is attached and the playbook is empty.">
              {(d) => (
                <>
                  <div className="klist">
                    {d.items.map((k) => (
                      <div key={k.name}>
                        <b>
                          {k.name} <span>{k.source}</span>
                        </b>
                        <small>{k.detail}</small>
                        <StateBadge badge={k.badge} />
                      </div>
                    ))}
                  </div>
                  <div className="hr" />
                  <Buttons labels={["Add a method"]} />
                  {d.playbook.length > 0 && (
                    <>
                      <div className="hr" />
                      <h3 className="ai-h">Playbook · lessons with their record</h3>
                      <ItemList items={d.playbook} />
                    </>
                  )}
                </>
              )}
            </Panel>}
          </div>
        </div>
      </div>
    </Frame>
  );
}
