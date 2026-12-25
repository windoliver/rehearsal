import { SuggestIdentifiers } from "./RecordIdentifiers";
import { KnowledgeMap } from "./KnowledgeMap";
import { FEW } from "./MapLevels";
import { shortLabel } from "./Connections";
import { useDrawn } from "./links";
import { Methods } from "./decision/Library";
import type { Found, FoundLead, Graph, Panel as PanelState, Proposal, WorldView } from "../view";
import { useState } from "react";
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

/** The links you confirmed. */
const confirmed = (g: Graph) => g.links.filter((l) => l.known === "confirmed");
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
const foundIn = (d: Found) => d.items.length + (d.once?.items.length ?? 0) + (d.held?.length ?? 0) + d.merges.length + d.unclassified.length + (d.identifiers?.length ?? 0) + (d.things?.length ?? 0) + (d.statuses?.length ?? 0) + leadsOf(d);

/** What waits for you here, in one sentence, or that nothing does. */
export function needs(d: Found | undefined, drafts: number): string {
  const n = (count: number, one: string, many: string) => count > 0 && count.toLocaleString("en") + " " + (count === 1 ? one : many);
  const wait = [
    n(drafts, "draft to confirm", "drafts to confirm"),
    d && n(d.items.length, "name to add or ignore", "names to add or ignore"),
    d && n((d.things?.length ?? 0) + (d.statuses?.length ?? 0), "suggestion to check", "suggestions to check"),
    d && n(d.merges.length, "possible duplicate", "possible duplicates"),
    d && n(d.unclassified.length, "record that fits no kind", "records that fit no kind"),
  ].filter((words): words is string => !!words);
  return wait.length ? "Waiting for you: " + new Intl.ListFormat("en").format(wait) + "." : "Nothing here needs you. The map shows who is linked to what.";
}

export function World({ which }: { which: string }) {
  const live = isLive();
  const add = live && served("today") ? new URLSearchParams(location.search).get("add") : null;
  const guided = add === "person";
  const { act, busy, notice } = useIntake();
  const [entry, setStart] = useState<Start | undefined>(() => {
    if (add === "hypothesis") return { mode: "thing", kind: "hypothesis" };
    if (add === "person" || add === "kind" || add === "thing" || add === "link") return { mode: add };
  });
  // A draft you did not start now waits below the map. One you write stays where you wrote it.
  const [writing, setWriting] = useState(!!entry);
  const [settings, showSettings] = useState(false);
  function open(s?: Start) {
    setStart(s);
    if (s) setWriting(true);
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
  const links = graph.status === "ready" ? confirmed(graph.data).length : 0;
  const summary = live && graph.status === "ready"
    ? [`${graph.data.nodes.length} confirmed`,
       links > 0 && `${links} modelled ${links === 1 ? "link" : "links"}`,
       links === 0 && "Shared records show who appeared together."].filter(Boolean).join(" · ")
    : vs.status === "ready" ? vs.view.summary : "";
  const intake = p((v) => v.panels.intake);
  // Reloading after "Save draft" must return to review, never create a duplicate.
  const reviewing = intake.status === "ready" && intake.data.pending?.some((d) => d.input.mode === "person");
  const start = entry?.mode === "person" && reviewing ? undefined : entry;
  const interview = (
    <Panel id="world.intake" title={guided ? "Add a person" : writing ? "Add something" : "Waiting for your answer"} panel={intake} isEmpty={() => false} empty="">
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
  // On a map with nothing on it yet, there is nothing to stand above.
  const below = !guided && !writing && graph.status === "ready" && graph.data.nodes.length > 0;
  const review = live && (guided || start || intake.status !== "ready" || !!intake.data.pending?.length) && interview;
  const found = p((v) => v.panels.found);
  const hasProposals = found.status !== "ready" || foundIn(found.data) > 0;
  // Leads, one-way addresses and chats nobody placed are only worth a look, so they do not
  // push the map down.
  const mapFirst = found.status === "ready" && graph.status === "ready" && graph.data.nodes.length > 0 &&
    foundIn(found.data) === leadsOf(found.data) + (found.data.held?.length ?? 0) + (found.data.identifiers?.length ?? 0);
  const once = found.status === "ready" && !guided ? found.data.once : undefined;
  const leading = {
    nodes: graph.status === "ready" ? graph.data.nodes : [],
    busy,
    ignore: (l: FoundLead) => void act("ignore", { id: l.id }),
    draft: ({ id, name }: FoundLead) => open({ mode: "thing", name: name ?? undefined, lead: id }),
  };
  const proposals = (
    <Panel id="world.found" title="Found in your records" note={live ? (mapFirst ? "Worth a look. Nothing to answer." : "Review before adding") : "counted, not guessed"} panel={found} isEmpty={(d) => foundIn(d) === 0} empty="Nothing new found in your records.">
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
              <p className="src">Worth a look. Not a fact.</p>
              <Leads title="Not in World yet" list={d.leads.not_in_world} others={d.items.length + things.length} {...leading}>
                {things.length > 0 && <DraftedThings things={things} act={act} busy={busy} />}
                {names}
              </Leads>
              <Leads title="Should talk" list={d.leads.should_talk} {...leading} />
              <Leads title="Much depends on it" list={d.leads.much_depends} {...leading} />
              {/* Something to know, and nothing to do: their records say it by themselves. */}
              <Leads title="Often together" list={d.leads.missing_link} {...leading} />
            </>}
            {d.once && <>
              {(d.items.length > 0 || leadsOf(d) + things.length > 0) && <div className="hr" />}
              <h3 className="ai-h">Wrote once</h3>
              <Proposals decide={decide} items={d.once.items} look />
            </>}
            {!!d.held?.length && <>
              {(d.items.length > 0 || leadsOf(d) > 0 || d.once) && <div className="hr" />}
              <h3 className="ai-h">Held back</h3>
              <Proposals decide={decide} items={d.held} look />
            </>}
            {!!d.identifiers?.length && <>
              {foundIn(d) > d.identifiers.length && <div className="hr" />}
              <SuggestIdentifiers suggestions={d.identifiers} act={act} busy={busy}
                targets={(field) => leading.nodes.filter((n) => d.targets?.[field]?.includes(n.id))} />
            </>}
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
        {live && !guided && found.status === "ready" && graph.status === "ready" && graph.data.nodes.length > 0 && (
          <p className="now" role="status">{needs(found.data, intake.status === "ready" ? intake.data.pending?.length ?? 0 : 0)}</p>
        )}
        {live && !guided && hasProposals && !mapFirst && proposals}
        {!below && review}
        <Panel id="world.graph" title="Knowledge map"
          note={/[?&](focus|me|ask|guides)\b/.test(location.search) ? "Select a node to show details"
            : graph.status === "ready" && graph.data.nodes.length <= FEW ? "Choose a person, project or thing" : "Choose a group, then a person, project or thing"}
          panel={graph} isEmpty={(d) => d.nodes.length === 0}
          empty={live && /[?&](focus|group)=/.test(location.search) ? "This card is unavailable." : once ? `${once.why}, so no one is suggested yet. Choose who to add under “Wrote once”.` : live && hasProposals ? "Your connections appear here after you add a person." : "No people, projects or things yet. Add a source or describe something to add."}>
          {(d) => <KnowledgeMap graph={d} />}
        </Panel>
        {below && review}
        {live && !guided && hasProposals && mapFirst && proposals}
        {live && !start && !guided && intake.status === "ready" && !intake.data.pending?.length &&
          graph.status === "ready" && graph.data.nodes.length === 0 && !hasProposals && interview}
        {live && <button className="model-toggle" aria-expanded={settings} onClick={() => showSettings(!settings)}>
          {settings ? "▾" : "▸"} Model settings
        </button>}
        {settings && intake.status === "ready" && <div className="src" data-settings="">Edit YAML in <code>{intake.data.folder}</code>. Reload World to validate your changes.</div>}
        {/* Issue 273: in the app, what the toggle opens is Settings, and keeps the model's words. */}
        <div className="two" hidden={live && !settings} data-settings={live ? "" : undefined}>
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
