// The map in three levels (#164): every group, one group, and one entity with its
// neighbourhood. MapLevels.tsx draws the first two, and SmallMap.tsx the first of a small
// world, where it is the map of everything. The entity view is the same local,
// access-checked projection as the card. No graph database, external layout service or
// shadow copy. Choosing an entity expands it in place (#165): Attached.tsx draws what is
// attached.
import { Fragment, useCallback, useEffect, useId, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Link } from "../app/Link";
import { navigate, useLocation } from "../app/router";
import { date, day } from "../time";
import { isLive, pick, served, useView, type ViewState } from "../data/source";
import { kindIcon, Pixel, type Icon } from "../parts/Pixel";
import { Rich } from "../parts/Rich";
import type { EntityView, Graph, GraphLink, GraphNode, Known, Linked, MapAnswer, MapCaps, MapView, Named, Overview } from "../view";
import { allId, attachment, covers, itemId, Ring, rows, visibleGroup, type Expanded, type Shown } from "./Attached";
import { APART, isApart, worked } from "./apart";
import { linkLabel, recordName, shortLabel, since } from "./Connections";
import { startsFrom } from "../view/estimate";
import { AttachedEntity, EntityDetails, partName, ReadEntity, quietLabel } from "./EntityDetails";
import { GuideMap } from "./GuideMap";
import { Importance, markSize } from "./Importance";
import { leadWhy } from "./Leads";
import { useForgetting } from "./erase";
import { AllGroups, counted, Crumbs, FEW, OneGroup, SPOT, useEscape, useMapUrl, useTopics, type Came } from "./MapLevels";
import { Concluded, pointed } from "./Knows";
import { onItsLine, SmallMap } from "./SmallMap";
import type { Comparison } from "./decision/Compare";
import { percent, sentence, useRemote } from "./decision/shared";
import { AboutLink, arrow, FILTERS, filtersOf, Legend, LinkFilters, mapUrl, useDrawn, useLegend, type Drawn } from "./links";
import "../styles/knowledge.css";

const cardUrl = (n: Pick<GraphNode, "id" | "kind">) => "/world/" + n.kind + "/" + encodeURIComponent(n.id);
/** Quiet this long, an entity is offered to forget. Nothing goes without the two asks. */
const UNTOUCHED_DAYS = 180;

/**
 * The question in the page's address, such as `?ask=top&kind=…`, as the server reads it.
 * The entity it is about is the one the map selects.
 */
function useAnswer(search: string) {
  const asked = new URLSearchParams(search).has("ask");
  const read = useCallback(() => {
    const fields = new URLSearchParams(search);
    const focus = fields.get("focus");
    for (const name of SPOT) if (name !== "group") fields.delete(name);
    if (focus) fields.set("entity", focus);
    // The other filters are the question's own only when it asks for links.
    const own = fields.get("ask") === "links";
    for (const name of FILTERS) if (!own || name === "touches") fields.delete(name);
    return "?" + fields.toString();
  }, [search]);
  const view = useView<MapView>("map", undefined, undefined, read, asked && served("map"));
  return asked ? pick(view, (v) => v) : null;
}

/** The entities an answer lists, in its order. */
const listed = (a: MapAnswer): Named[] => [
  ...a.entities, ...a.candidates, ...a.leads.flatMap((l) => l.entities),
  ...a.both_ways.map((r) => r.entity), ...a.passes_through.map((r) => r.via),
];

export function KnowledgeMap({ graph }: { graph: Graph }) {
  const { search: address } = useLocation();
  const to = useMapUrl();
  const params = new URLSearchParams(address);
  const mine = params.has("me");
  const requested = params.get("focus");
  const answer = useAnswer(address);
  const question = params.get("ask")?.replaceAll("-", "_");
  const ranks = question === "top";
  const asks = ranks || question === "both_ways" || question === "passes_through";
  const [query, search] = useState(params.get("words") ?? "");
  const [browsing, browse] = useState(false);
  const [more, showMore] = useState(false);
  const [drawn, setDrawn] = useState<Drawn[]>([]);
  const words = query.trim().toLowerCase();
  const topics = useTopics(browsing ? words : "");
  // An answer is about entities, so it opens on the first one it lists. One that found
  // nothing opens on no one, and leaves the map as it was. So does the ranking of them all.
  const first = answer?.status === "ready" ? listed(answer.data)[0]?.id : undefined;
  const every = ranks && !["kind", "group", "state", "since"].some((only) => params.has(only));
  const nothing = every || (answer?.status === "ready" && !first && !answer.data.entity && !answer.data.matched);
  const depth = mine ? "you" : requested !== null || (answer && !nothing) ? "entity" : params.has("group") ? "group" : "map";
  const start = requested ?? first ?? graph.start;
  const focus = depth === "entity" ? graph.nodes.find((n) => n.id === start) : undefined;
  const group = graph.groups.find((g) => g.id === (focus ? focus.group : depth === "group" ? params.get("group") : undefined));
  // A small world has no group step: the map draws every entity, and an entity goes back to it.
  const few = graph.nodes.length <= FEW;
  const above = few && depth === "entity" ? undefined : group;
  const came: Came = useRef(null);
  useEffect(() => {
    came.current = { group: group?.id, entity: focus?.id };
  });
  // Off by default. It takes the place of the drawing, and turning it off goes back to the same level.
  const guides = isLive() && served("today") && params.has("guides");
  // The part that holds a view or a filter opens with it, so you see how to go back.
  const chosen = asks || guides || filtersOf(address).size > 0;
  useEffect(() => {
    if (chosen) showMore(true);
  }, [chosen]);
  if ((requested !== null && !mine && !focus) || (depth === "group" && !group))
    return <p role="status">This {depth === "group" ? "group" : "card"} is unavailable. <Link href="/world">Open map</Link></p>;

  // Search and explicit answers see the whole model. Only the drawing changes.
  const showQuiet = params.get("quiet") === "1" || !!answer || (requested !== null && focus?.state === "quiet");
  // An answer shows quiet entities without being asked to. The rest of the map does not.
  const keepQuiet = showQuiet && !answer;
  const contactIds = mine ? new Set(graph.contacts) : null;
  const quiet = graph.nodes.filter((n) => n.state === "quiet" && (!contactIds || contactIds.has(n.id)));
  const nodes = showQuiet ? graph.nodes : graph.nodes.filter((n) => n.state === "active");
  const visible = new Map(nodes.map((n) => [n.id, n]));
  const within = (id: string) => depth !== "group" || visible.get(id)?.group === group?.id;
  // Drafts too.
  const stated = graph.links.filter(
    (l) => l.known !== "observed" && visible.has(l.from) && visible.has(l.to) && (within(l.from) || within(l.to)),
  );
  // "Model links" is the filter by how a link is known, with one press.
  const models = params.get("known") !== "observed";
  function toggleModels() {
    if (models) params.set("known", "observed");
    else params.delete("known");
    navigate(params.size ? "/world?" + params : "/world");
  }
  const says = (text: string) => text.toLowerCase().includes(words);
  const called = (n: GraphNode) => n.also?.find(says);
  const groups = words ? graph.groups.filter((g) => says(g.name)) : [];
  const matches = graph.nodes
    .filter((n) => says(n.name + " " + n.kind) || called(n))
    .sort((a, b) => a.place - b.place);
  function toggleQuiet() {
    if (showQuiet) {
      params.delete("quiet");
      if (focus?.state === "quiet") return navigate(to({ group: focus.group }));
    } else {
      params.set("quiet", "1");
    }
    navigate(params.size ? "/world?" + params : "/world");
  }
  /** Go to what a search found, or to a neighbour. */
  function go(href: string) {
    search("");
    browse(false);
    // The field has done its work. The level that opens takes the keyboard focus.
    (document.activeElement as HTMLElement | null)?.blur();
    navigate(href);
  }
  // With no server behind it, the page has the card of an entity and not its neighbourhood.
  const cards = !isLive() || !served("entity");
  const visit = (id: string) => go(cards ? cardUrl(graph.nodes.find((n) => n.id === id)!) : to({ focus: id, quiet: keepQuiet }));
  const visitGroup = (id: string) => go(to({ group: id, quiet: keepQuiet }));
  const visitTopic = (t: { name: string; entity: Named }) => go(to({ focus: t.entity.id, open: true, topic: t.name, quiet: keepQuiet }));
  function only() {
    if (groups.length + matches.length > 1) return;
    if (matches.length) visit(matches[0].id);
    else if (groups.length) visitGroup(groups[0].id);
    else if (topics?.total === 1) visitTopic(topics.items[0]);
  }
  function toggleGuides() {
    const at = new URLSearchParams(SPOT.flatMap((name) => (params.has(name) ? [[name, params.get(name)!]] : [])));
    navigate(mapUrl(address, [at.toString(), !guides && "guides"].filter(Boolean).join("&")));
  }
  const otherView = mapUrl(address, [mine ? "" : "me", showQuiet ? "quiet=1" : ""].filter(Boolean).join("&"));
  let drawing: ReactNode;
  if (guides) {
    drawing = <GuideMap nodes={graph.nodes} onDraw={setDrawn} />;
  } else if (mine) {
    const contacts = graph.contacts.flatMap((id) => visible.get(id) ?? []);
    drawing = <MyConnections contacts={contacts} caps={graph.caps} hidden={!showQuiet && quiet.length > 0} onDraw={setDrawn} />;
  } else if (depth === "map" && !few) {
    drawing = <AllGroups graph={graph} quiet={keepQuiet} came={came} />;
  } else if (depth === "map" || depth === "group") {
    const at = params.get("at") ?? undefined;
    const address = (n: GraphNode) => (cards ? cardUrl(n) : to({ focus: n.id, open: true, quiet: keepQuiet }));
    drawing = depth === "map" ? (
      <SmallMap graph={graph} visible={visible} came={came} address={address} onDraw={setDrawn} />
    ) : (
      <OneGroup key={group!.id + "|" + at} graph={graph} group={group!} visible={visible} all={params.has("all")} at={at}
        quiet={keepQuiet} came={came} address={address} up={() => navigate(to({ quiet: keepQuiet }))} onDraw={setDrawn} />
    );
  } else if (!focus || !visible.has(focus.id)) {
    drawing = <p role="status">Nothing is active. Search, or show quiet ones to explore the map.</p>;
  } else {
    const opened = params.has("open"), topic = params.get("topic") ?? undefined, item = params.get("item") ?? undefined;
    drawing = (
      <Neighbourhood key={[focus.id, opened, topic, item].join("|")} focus={focus} visible={visible} showQuiet={showQuiet} caps={graph.caps}
        visit={visit} onDraw={setDrawn} focusPin={requested !== null && !browsing} opened={opened} topic={topic} item={item} above={above?.name ?? "Map"}
        up={requested === null ? undefined : () => navigate(to({ group: above?.id, quiet: keepQuiet }))} />
    );
  }
  return (
    <div className="km">
      <div
        className="km-search"
        onBlur={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget)) browse(false);
        }}
        onKeyDown={(e) => {
          if (e.key !== "Escape" || !browsing) return;
          // Close the results and stay on this level.
          e.preventDefault();
          search("");
          browse(false);
        }}
      >
        <input
          type="search"
          aria-label="Find a name, a group or a topic"
          placeholder="Find by name, type or topic…"
          value={query}
          onFocus={() => browse(true)}
          onClick={() => browse(true)}
          aria-expanded={browsing}
          onChange={(e) => {
            search(e.target.value);
            browse(true);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") only();
          }}
        />
        {isLive() && (
          <>
            {/* In a small world the map has you in the middle already. */}
            {(mine || !few) && <Link href={otherView}>{mine ? "Whole map" : "My connections"}</Link>}
            <button type="button" className="km-more" aria-expanded={more} aria-controls="km-views" onClick={() => showMore(!more)}>
              More views
            </button>
            <div id="km-views" className="km-views" hidden={!more}>
              {served("map") && <>
                <Link href="/world?ask=top" aria-current={ranks ? "page" : undefined}>Most important</Link>
                <Link href="/world?ask=both_ways" aria-current={question === "both_ways" ? "page" : undefined}>Both ways</Link>
                <Link href="/world?ask=passes_through" aria-current={question === "passes_through" ? "page" : undefined}>Passes through</Link>
              </>}
              {served("today") && (
                <label className="km-quiet km-guides">
                  <input type="checkbox" role="switch" checked={guides} onChange={toggleGuides} />
                  Guides
                </label>
              )}
              {!mine && !guides && stated.length > 0 && (
                <button type="button" className="km-filter" data-tone="model" aria-pressed={models} onClick={toggleModels}
                  title="Show or hide the links you confirmed and your drafts">
                  Model links
                </button>
              )}
              {!mine && !guides && <LinkFilters graph={graph} />}
            </div>
          </>
        )}
        {browsing && (
          <div className="km-results">
            {!matches.length && !groups.length && (!words || !isLive() || topics?.total === 0) && <span>No matches in World</span>}
            {groups.map((g) => (
              <button key={g.id} aria-label={"Show the group " + g.name} onMouseDown={(e) => e.preventDefault()} onClick={() => visitGroup(g.id)}>
                {g.name} <small>group · {g.entities.toLocaleString("en")} inside</small>
              </button>
            ))}
            {matches.slice(0, graph.caps.results).map((n) => (
              <button key={n.id} aria-label={"Show " + n.name} aria-description={quietLabel(n)}
                onMouseDown={(e) => e.preventDefault()} onClick={() => visit(n.id)}>
                {n.name} <small>{n.kind}{!says(n.name) && called(n) && " · also called " + called(n)}{n.state === "quiet" && " · " + quietLabel(n)}</small>
              </button>
            ))}
            {matches.length > graph.caps.results && <small>Showing {graph.caps.results} of {matches.length}. Narrow your search.</small>}
            {topics?.items.map((t) => (
              <button key={"topic " + t.name} aria-label={`Show the topic ${t.name} at ${t.entity.name}`}
                onMouseDown={(e) => e.preventDefault()} onClick={() => visitTopic(t)}>
                {t.name} <small>topic · {t.records} {t.records === 1 ? "record" : "records"} with {t.entity.name}</small>
              </button>
            ))}
            {topics && topics.total > topics.items.length && <small>Showing {topics.items.length} of {topics.total} topics. Narrow your search.</small>}
          </div>
        )}
      </div>
      {!answer && !guides && quiet.length > 0 && (
        <div className="km-quiet">
          <label>
            <input type="checkbox" role="switch" checked={showQuiet} onChange={toggleQuiet} />
            Show quiet ones
          </label>
          <span aria-live="polite">
            {quiet.length.toLocaleString("en")} quiet {showQuiet ? "included" : "hidden"}
          </span>
          <span>
            Quiet means no records in 60 days and nothing open.{" "}
            {isLive() && served("map") && <Link href={"/world?ask=quiet&days=" + UNTOUCHED_DAYS}>Untouched for {UNTOUCHED_DAYS} days</Link>}
          </span>
        </div>
      )}
      {asks && answer?.status === "ready" && answer.data.ask === question && <Answer a={answer.data} byId={visible} />}
      {!mine && !guides && <Crumbs group={above} entity={focus} quiet={keepQuiet} />}
      {drawing}
      {(depth !== "map" || few || guides) && <Legend drawn={drawn} />}
      <Importance how={graph.importance} />
      {answer && answer.status !== "ready" && (
        <p role={answer.status === "failed" ? "alert" : "status"}>{answer.status === "failed" ? answer.error : "Reading the map…"}</p>
      )}
      {!asks && answer?.status === "ready" && <Answer a={answer.data} byId={visible} />}
      {!answer && !mine && !guides && <Stated key={depth + group?.id + focus?.id} byId={visible} most={graph.caps.results}
        links={stated.filter((l) => l.drawn && (!focus || l.from === focus.id || l.to === focus.id))} />}
      {keepQuiet && !guides && depth === "entity" && quiet.length > 0 && (
        <div className="km-links km-quiet-list" role="group" aria-label="Quiet ones">
          {quiet.map((n) => (
            <button key={n.id} type="button" onClick={() => visit(n.id)}>
              {n.name} <small>{quietLabel(n)}</small>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** The links you stated, in words. The first few, until you ask for the rest. */
function Stated({ links, byId, most }: { links: GraphLink[]; byId: Map<string, GraphNode>; most: number }) {
  const [all, show] = useState(false);
  const end = (id: string) => {
    const n = byId.get(id)!;
    return <Link href={cardUrl(n)} title={quietLabel(n)}>{n.name}</Link>;
  };
  if (!links.length) return null;
  return (
    <div className="relation-list km-links">
      {links.slice(0, all ? undefined : most).map((l, i) => (
        <span key={i}>
          {end(l.from)} → {end(l.to)} · {l.label}
          {l.known === "assumed" && " · assumed, not confirmed"}
        </span>
      ))}
      {links.length > most && (
        <button type="button" className="btn btn-s" onClick={() => show(!all)}>
          {all ? "Show the first " + most : `Show all ${links.length.toLocaleString("en")} links`}
        </button>
      )}
    </div>
  );
}

/** The rows of an answer, where the map lists its links. They are the ones the CLI and an agent get. */
function Answer({ a, byId }: { a: MapAnswer; byId: Map<string, GraphNode> }) {
  const at = useMapUrl();
  const to = (n: Named) => <Link href={at({ focus: n.id })}>{n.name}</Link>;
  const named = (n: Named) => {
    const node = byId.get(n.id);
    return <>{to(n)}{node?.state === "quiet" && " · " + quietLabel(node)}</>;
  };
  const tie = (l: MapAnswer["links"][number]) => (
    <>{to(l.from)} {arrow(l)} {to(l.to)} · {l.label}{l.known === "assumed" && " · assumed, not confirmed"}</>
  );
  // The quiet ones can be forgotten from here, each on its own row.
  const forgettable = a.ask === "quiet" && isLive();
  const ranked = a.ask === "top";
  const rows: ReactNode[] = [
    ...(a.entity ? [<>{named(a.entity)} · {a.entity.why}</>] : []),
    ...(forgettable || ranked ? [] : a.entities.map((n) => <>{named(n)} · {n.why}</>)),
    ...a.links.map(tie),
    ...a.paths.map((chain) => chain.map((l, i) => <span key={i}>{i > 0 && " · "}{tie(l)}</span>)),
    ...a.leads.map((l) => <>{l.name ?? l.entities.map((n, i) => <span key={n.id}>{i > 0 && " and "}{to(n)}</span>)} · {leadWhy(l)}</>),
    ...a.candidates.map((n) => <>{named(n)} · {n.kind} · {n.id}</>),
  ];
  const shown = a.entities.length + a.links.length + a.paths.length + a.leads.length + a.both_ways.length + a.passes_through.length;
  return (
    <div role="group" aria-label="Answer" className="relation-list km-links">
      <strong>{a.asked}</strong>
      <span>{a.matched} {a.about ? "links" : "matched"}{shown < a.matched && `, ${shown} shown`}</span>
      <Link href="/world?quiet=1">Show every link</Link>
      {a.note && <span>{a.note}</span>}
      {(ranked || a.ask === "both_ways" || a.ask === "passes_through") && shown < a.matched && (
        <Link href={`/world?ask=${a.ask}&limit=${a.matched}`}>Show all {a.matched}</Link>
      )}
      {ranked && (
        <ul className="km-ranked">
          {a.entities.map((n) => <li key={n.id}><strong>{named(n)}</strong> <small>{n.why}</small></li>)}
        </ul>
      )}
      {a.both_ways.length > 0 && (
        <table className="km-asks" aria-label="Open asks">
          <thead><tr><th scope="col">Name</th><th scope="col">You owe</th><th scope="col">They owe</th><th scope="col">Last exchange</th></tr></thead>
          <tbody>
            {a.both_ways.map((r) => (
              <tr key={r.entity.id}>
                <th scope="row">{to(r.entity)}{r.one_way && <strong>One way</strong>}</th>
                <td>{r.you_owe}</td><td>{r.owed_to_you}</td>
                <td>{r.last_exchange ? day(r.last_exchange) : "None recorded"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {a.passes_through.map((r) => (
        <div className="km-passage" key={r.via.id}>
          <strong>{to(r.via)} · {r.count} {r.count === 1 ? "pair" : "pairs"}</strong>
          {r.count > r.pairs.length && <> · {r.pairs.length} shown</>}
          {r.pairs.map(([left, right]) => (
            <div key={left.entity.id + "/" + right.entity.id}>
              {to(left.entity)} and {to(right.entity)} share no record.
              <details>
                <summary>Show records</summary>
                {[left, right].map((side) => (
                  <div key={side.entity.id}>
                    {r.via.name} with {side.entity.name} · {counted(side.count, "shared record", "shared records")}
                    {side.count > side.records.length && <> · newest {side.records.length} shown</>}
                    <ul>{side.records.map((e) => (
                      <li key={e.id}>{day(e.at)} · {e.kind} {e.source && `· ${e.source}`} · {e.id}</li>
                    ))}</ul>
                  </div>
                ))}
              </details>
            </div>
          ))}
        </div>
      ))}
      {forgettable && <Untouched entities={a.entities} named={named} />}
      {rows.map((row, i) => <span key={i}>{row}</span>)}
    </div>
  );
}

/** The quiet ones an answer lists, each with Forget: the Entity card's erase, asked twice. */
function Untouched({ entities, named }: { entities: MapAnswer["entities"]; named: (n: Named) => ReactNode }) {
  const forget = useForgetting();
  return (
    <>
      {entities.map((n) => (
        <div key={n.id} className="km-untouched">
          <span>{named(n)} · {n.why}</span>
          {forget.button(n.id, n.name, "Forget " + n.name, "btn btn-s")}
          {forget.dialog(n.id)}
        </div>
      ))}
      {forget.note}
    </>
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
  /** It stands for a link to another entity, known this way. */
  known?: Known | "apart";
  symbol: string;
  icon?: Icon;
  caption?: string;
  compact?: string;
  provenance?: string;
  /** The id of the entity it stands for. Choosing the pin expands it. */
  entity?: string;
  /** The score of that entity. Its mark is larger with a higher one. */
  score?: number;
  quiet?: string;
};
/** One thing the panel can show, on the map or not. */
type Step = Pick<Pin, "id" | "tone" | "title" | "body">;
/** Where the links of an entity stand around it, in percent of the stage: the first on the
 * right, over its decision, then below it, then on the left. */
const SLOTS = [[82, 18], [48, 83], [17, 20], [17, 76], [17, 48]] as const;

// "You" is a view of your exchanges, never a synthetic contact or a
// causal relationship. Prefix contact IDs so they cannot collide with map pins.
function MyConnections({ contacts, caps, hidden, onDraw }: {
  contacts: GraphNode[];
  caps: MapCaps;
  hidden: boolean;
  onDraw: (drawn: Drawn[]) => void;
}) {
  const [selection, select] = useState("focus");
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
      icon: "you",
      body: (
        <>
          <h3>Your conversations</h3>
          <p>
            {contacts.length
              ? "Choose someone to see the messages you exchanged, then open their card for the original words."
              : hidden ? "Your contacts are quiet. Show quiet ones to see your conversations."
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
  for (const [i, contact] of contacts.slice(0, caps.contacts).entries()) {
    const a = contact.totals;
    const [x, y] = positions[i];
    const name = shortLabel(contact.name);
    pins.push({
      id: "contact:" + contact.id,
      tone: "fact",
      title: "Messages",
      label: name,
      quiet: quietLabel(contact),
      score: contact.score,
      x,
      y: contact.state === "quiet" ? Math.min(y, 75) : y,
      symbol: "✉",
      relation: i < 2 ? (a.sent && a.received ? "Exchanged" : a.sent ? "Sent" : "Received") : undefined,
      body: (
        <>
          <h3>{contact.name}</h3>
          <p>
            {a.sent} sent · {a.received} received
          </p>
          <p>Includes only messages matched to this contact. Missing threads can change these counts.</p>
          <Link href={cardUrl(contact)}>Open {name}’s card ↗</Link>
          <ReadEntity key={contact.id} id={contact.id} caps={caps} />
        </>
      ),
    });
  }
  const current = pins.find((p) => p.id === selection) ?? pins[0];
  return (
    <div className="km-workspace">
      <div className="km-board">
        <MapDiagram pins={pins} active={current} choose={select} onDraw={onDraw} />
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
const linkKey = (link: Connection) => JSON.stringify([link.id, link.label, link.incoming, link.known, link.since]);
/** What a link is, in a few words. Only a link you confirmed is a relation of the model. */
/** Where the one in the middle stands. */
const FOCUS = { x: 48, y: 48 };
const standing = (l: Connection) =>
  l.known === "observed" ? "Shared evidence" : l.known === "assumed" ? "Assumed, not confirmed" : "Model assumption";

function Neighbourhood({ focus, visible, showQuiet, caps, visit, onDraw, focusPin, opened, topic, item, above, up }: {
  focus: GraphNode;
  visible: Map<string, GraphNode>;
  showQuiet: boolean;
  caps: MapCaps;
  visit: (id: string) => void;
  onDraw: (drawn: Drawn[]) => void;
  focusPin: boolean;
  /** It came from its group, so what is attached to it is shown, with this topic chosen. */
  opened: boolean;
  topic?: string;
  /** Or this open request or promise, by its id, as Today links to it (issue 270). */
  item?: string;
  /** The name of its group, and how to go back there. */
  above: string;
  up?: () => void;
}) {
  const drawn = useDrawn();
  const board = useRef<HTMLDivElement>(null);
  const state = useView<EntityView>("entity/" + encodeURIComponent(focus.id), undefined, undefined, drawn);
  const topicId = topic && itemId("topics", topic);
  const askId = item && itemId("promises", item);
  const [selection, select] = useState(topicId || askId || "focus");
  const [walking, walk] = useState(false);
  // The expanded entity. One at a time: expanding another folds it.
  const [open, expand] = useState<{ pin: string; id: string } | null>(opened ? { pin: "focus", id: focus.id } : null);
  const linked = useView<EntityView>("entity/" + encodeURIComponent(open?.id ?? ""), undefined, undefined, drawn, open !== null && open.id !== focus.id);
  // With the map drawn, MapDiagram goes up.
  useEscape(state.status === "ready" && state.view.overview ? undefined : up);
  if (state.status === "loading") return <p role="status">Loading context…</p>;
  if (state.status === "failed") return <p role="alert">{state.error}</p>;
  const v = state.view,
    o = v.overview;
  if (!o) return <Link href={cardUrl(focus)}>Open {focus.name}</Link>;
  const visibleConnections = o.links.filter((l) => visible.has(l.id));
  const name = shortLabel(focus.name);
  // How the two relate, where your agent read that, says more than what they share.
  const relates = (id: string) => o.knows?.find((k) => k.topic === "between" && [k.about, k.with?.id].includes(id));
  const links = visibleConnections.filter((l) => l.drawn).sort((a, b) => Number(!relates(a.id)) - Number(!relates(b.id)));
  // Keep the first landmarks fixed. A selection outside the slots takes the last one.
  const tied = (o.knows ?? []).flatMap((k) => {
    const other = k.about === focus.id ? k.with?.id : k.about;
    const node = k.topic === "between" && other && !o.links.some((l) => l.id === other) && visible.get(other);
    return node ? [{ k, node }] : [];
  }).slice(0, 2);
  const visibleLinks = links.filter((l) => !l.crowd).slice(0, caps.links - tied.length);
  const picked = links.find(l => linkKey(l) === selection);
  if (picked && !visibleLinks.includes(picked)) visibleLinks[Math.min(visibleLinks.length, caps.links - tied.length - 1)] = picked;
  const connections = links.length > caps.links && (
    <details className="km-index">
      <summary>All {links.length} connections</summary>
      {links.map(l => (
        <button type="button" key={linkKey(l)} onClick={() => {
          walk(false);
          select(linkKey(l));
          requestAnimationFrame(() => board.current?.querySelector<HTMLButtonElement>('.km-pin[aria-pressed=true]')?.focus());
        }}>
          <b>{l.name}</b> · {standing(l)} · {l.label}
        </button>
      ))}
    </details>
  );
  const beliefs = v.panels.beliefs.status === "ready" ? v.panels.beliefs.data.rows : [];
  const records = [...o.recent].reverse();
  const pins: Pin[] = [];
  const recordTitle = (r: Overview["recent"][number]) =>
    ["Received", "Sent"].includes(r.direction) ? r.direction + " message" : recordName(r);
  // The walkthrough starts with the newest records. The picture leaves them out: one message
  // says nothing of how things are linked. They are in the panel, and around the entity.
  const newest = records.slice(-2).map((r, i): Step => ({
    id: "record" + i,
    tone: "fact",
    title: r.direction === "Transcript" ? "Turn " + (i + 1) : recordTitle(r),
    body: (
      <>
        <h3>{r.title || recordTitle(r)}</h3>
        <small>
          {r.direction === "Transcript" && "Imported "}
          {date(r.at)}
        </small>
        <blockquote>{r.body || "No text in this record."}</blockquote>
        <p>
          {r.source} · {recordTitle(r)}
        </p>
        {records.length > 2 && (
          <details>
            <summary>Earlier excerpts</summary>
            {records.slice(0, -2).map((row, n) => (
              <p key={n}>
                {date(row.at)} · {row.source}
                <br />
                {row.body || row.title}
              </p>
            ))}
          </details>
        )}
      </>
    ),
  }));
  pins.push({
    id: "focus",
    tone: "entity",
    title: focus.kind,
    label: name,
    quiet: quietLabel(focus),
    ...FOCUS,
    symbol: "◆",
    icon: kindIcon(focus.kind),
    entity: focus.id,
    score: focus.score,
    body: (
      <EntityDetails view={v} caps={caps}>
        {connections}
        {o.recent[0]?.body && !["Sent", "Received"].includes(o.recent[0].direction) && (
          <blockquote>
            {o.recent[0].body}
            <small>
              {o.recent[0].source} · {date(o.recent[0].at)}
            </small>
          </blockquote>
        )}
        {!o.recent.length && <p>{v.summary}</p>}
        {v.modelled.length > 0 && (
          <details>
            <summary>{v.modelled.length} model {v.modelled.length === 1 ? "part" : "parts"}</summary>
            {v.modelled.map((m, i) => (
              <div className="km-meta" key={i}>
                {partName(m.part)} · {m.grounding}
              </div>
            ))}
          </details>
        )}
      </EntityDetails>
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
                {day(row.lastSeen)} · {row.evidence}
              </small>
              <p>
                {row.when} → <b>{row.then}</b>
              </p>
              <span>
                <Rich value={row.state.text} /> · {Math.round(100 * row.confidence)}% confidence
              </span>
              {row.citations?.map((text, n) => <blockquote key={n}><Rich value={text} /></blockquote>)}
            </div>
          ))}
          {v.panels.changes.status === "ready" && v.panels.changes.data.items.length > 0 && (
            <details>
              <summary>Change history</summary>
              {v.panels.changes.data.items.map((change, i) => (
                <p key={i}>
                  <Rich value={change.title} />
                  <br />
                  {change.detail?.map((part, n) => <Fragment key={n}>{n > 0 && " "}<Rich value={[part]} /></Fragment>)}
                </p>
              ))}
            </details>
          )}
        </>
      ),
    });
  }
  /** `at` is the entity the link is listed under. `behind` lists its records at once. */
  const linkBody = (l: Linked, behind: boolean, at: { id: string; name: string } = focus) => (
    <AboutLink key={linkKey(l)} l={l} from={l.incoming ? l : at} to={l.incoming ? at : l} behind={behind}>
      <button className="btn" onClick={() => visit(l.id)}>
        Show {shortLabel(l.name)}
      </button>
    </AboutLink>
  );
  // Keep a stable overview even when many people attend one meeting. Every
  // neighbour remains reachable from the selected link's list.
  visibleLinks.forEach((l, i) => {
    const [x, y] = SLOTS[i];
    const quiet = quietLabel(visible.get(l.id)!);
    const known = relates(l.id);
    const [from, to] = known?.about === l.id ? [{ x, y }, FOCUS] : [FOCUS, { x, y }];
    pins.push({
      id: linkKey(l),
      known: isApart([l]) ? "apart" : l.known,
      provenance: l.known === "observed"
        ? (l.records ? "Observed together · " : APART + " · ") + l.label + ". No influence is implied."
        : standing(l) + " · " + l.label + (l.since ? " · since " + date(since(l)) : ""),
      tone: l.known === "observed" ? "fact" : "model",
      title: l.known === "observed" ? l.label : l.known === "assumed" ? "Assumed · " + l.relation : l.relation,
      label: shortLabel(l.name),
      quiet,
      x,
      // "Quiet since" is one more line under a name.
      y: quiet ? Math.min(y, 75) : y,
      relation: known ? pointed(known.short, from, to) : l.known === "observed" ? onItsLine(l) : l.known === "assumed" ? l.relation + " (draft)" : l.relation,
      symbol: l.known === "observed" ? "◆" : l.incoming ? "←" : "→",
      icon: l.known === "observed" ? kindIcon(l.kind) : undefined,
      entity: l.id,
      score: visible.get(l.id)!.score,
      body: (
        <>
          {known && <Concluded k={known} />}
          {linkBody(l, !known)}
          {connections}
          {open?.id === l.id ? <AttachedEntity key={l.id} state={linked} caps={caps} /> : <ReadEntity key={l.id} id={l.id} caps={caps} />}
          <p>
            <Link href={cardUrl(l)}>Open {shortLabel(l.name)}’s card ↗</Link>
          </p>
        </>
      ),
    });
  });
  // Those your agent ties to it, though no record has the two together.
  tied.forEach(({ k, node }, i) => {
    const [x, y] = SLOTS[visibleLinks.length + i];
    const quiet = quietLabel(node);
    pins.push({
      id: "apart:" + node.id,
      known: "apart",
      provenance: APART + " · " + k.says,
      tone: "model",
      title: APART,
      label: shortLabel(node.name),
      quiet,
      x,
      y: quiet ? Math.min(y, 75) : y,
      relation: k.about === node.id ? pointed(k.short, { x, y }, FOCUS) : pointed(k.short, FOCUS, { x, y }),
      symbol: "◆",
      icon: kindIcon(node.kind),
      entity: node.id,
      score: node.score,
      body: (
        <>
          <h3>{shortLabel(name)} ⋯ {shortLabel(node.name)}</h3>
          <Concluded k={k} />
          <p><small>{worked("the two")}</small></p>
          <p>
            <button className="btn" onClick={() => visit(node.id)}>Show {shortLabel(node.name)}</button>{" "}
            <Link href={cardUrl(node)}>Open {shortLabel(node.name)}’s card ↗</Link>
          </p>
        </>
      ),
    });
  });
  if (links.length < 2 && o.topics.length && !o.knows)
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
          <p>These are message subjects and event titles. Matching words alone never confirm a link.</p>
        </>
      ),
    });
  if (o.decision && served("compare")) {
    const d = o.decision;
    pins.push({
      id: "decision",
      tone: "run",
      title: "Decision",
      caption: "Open decision",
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
          <small>{date(entry.at)}</small>
          <p>Recorded choice · {entry.choice}</p>
          <p>Check the Ledger for the outcome and any corrections.</p>
          <Link href="/ledger">Open Ledger</Link>
        </>
      ),
    });
  }
  // A change in the records can move a link to another pin, or off the map.
  const around = open && (pins.find((p) => p.id === open.pin && p.entity === open.id) ?? pins.find((p) => p.entity === open.id));
  const its: Overview | undefined =
    around?.entity === focus.id ? o : linked.status === "ready" && linked.view.overview?.node.id === open?.id ? linked.view.overview : undefined;
  const steps: Step[] = [...newest, ...pins];
  const selected = steps.find((p) => p.id === selection) ?? around ?? pins.find((p) => p.id === "focus")!;
  const index = steps.indexOf(selected);
  const bodies: Expanded["bodies"] = {
    showQuiet,
    link: (l) => linkBody(l, false, its?.node),
    question: (q) => (served("compare") ? <Decision decision={q} /> : <h3>{q.text}</h3>),
  };
  const attached = its?.attached.map((group) => visibleGroup(group, showQuiet));
  const groups: ViewState<Shown[]> = attached
    ? { status: "ready", view: attached }
    : linked.status === "failed"
      ? linked
      : { status: "loading" };
  const chosen = (id: string) => around && its && attached && attachment(attached, id, its.node.id, caps.page, bodies);
  // A topic that a search found may not be one of the first few. Show it with them all.
  const rest = selection === topicId && !chosen(selection) && around?.id === "focus" ? chosen(allId("topics")) : undefined;
  // So may an ask Today links to: show it among all the open requests and promises.
  const asks = selection === askId && !chosen(selection) && around?.id === "focus" ? chosen(allId("promises")) : undefined;
  const found = (rest && { ...rest, title: "Topic", body: <><h3>{topic}</h3><p>A message subject or event title in the records of {name}.</p>{rest.body}</> }) || asks;
  const shown = chosen(selection) || found || selected;
  const choose = (id: string) => {
    select(id);
    walk(false);
  };
  function fold() {
    if (around) select(around.id);
    expand(null);
  }
  // Opened from its group, it goes back there. Expanded here, it folds first.
  const leave = opened && around?.id === "focus" && up ? up : fold;
  function chooseEntity(pin: Pin) {
    if (around === pin && shown === pin) return fold();
    choose(pin.id);
    expand({ pin: pin.id, id: pin.entity! });
  }
  return (
    <>
      <div className="km-workspace">
        <div className="km-board" ref={board}>
          <MapDiagram
            pins={pins}
            active={pins.find((p) => p === shown)}
            focusPin={focusPin}
            choose={choose}
            chooseEntity={chooseEntity}
            onDraw={onDraw}
            expanded={around ? { pin: around.id, name: around.label, x: around.x, y: around.y, groups, bodies, selected: selection, choose, fold: leave } : undefined}
            up={up}
            words={[
              `${name}, ${focus.kind}. ${quietLabel(focus) ?? "Active"}`,
              links.length ? `${links.length} ${links.length === 1 ? "connection" : "connections"}: ${visibleLinks.map((l) => `${shortLabel(l.name)}, ${l.known === "assumed" ? "assumed, " : ""}${linkLabel(l)}`).join("; ")}${links.length > visibleLinks.length ? "; and more" : ""}` : "No connections",
              around && around.label + " is expanded",
            ].filter(Boolean).join(". ") + "."}
          />
          <div className="km-guide">
            {walking ? (
              <>
                <button className="btn" disabled={index === 0} onClick={() => select(steps[index - 1].id)}>
                  Previous
                </button>
                <span>
                  {index + 1} / {steps.length}
                </span>
                {index + 1 < steps.length ? (
                  <button className="btn" onClick={() => select(steps[index + 1].id)}>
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
                  {around
                    ? `${around.label} is expanded. Escape or a click on the background ${leave === fold ? "folds it" : "goes back to " + above}.`
                    : `${pins.length} nodes · ${name}`}
                  {links.length > caps.links && " · " + visibleLinks.length + " of " + links.length + " connections"}
                  {visibleConnections.length > links.length && " · " + (visibleConnections.length - links.length) + " hidden"}
                </span>
                {steps.length > 1 && (
                  <button
                    className="btn"
                    onClick={() => {
                      expand(null);
                      walk(true);
                      select(steps[0].id);
                    }}
                  >
                    Walk through →
                  </button>
                )}
              </>
            )}
          </div>
        </div>
        <section key={selection} className="km-detail" aria-label="Selected context" aria-live="polite" data-tone={shown.tone}>
          <small className="km-kicker">{shown.title}</small>
          {shown.body}
          <Link className="km-open" data-scored={String(focus.scored)} href={cardUrl(focus)}>
            Open {name}’s card ↗ · <span>{focus.scored ? "scored or exact" : "assumed"}</span>
          </Link>
        </section>
      </div>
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
      <small>{date(decision.at)}</small>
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
                  {c.lead.stated
                    ? shown.anchor?.scored ? "Adjusted starting estimate" : sentence(startsFrom(c.lead.stated.counted))
                    : shown.anchor?.scored ? "Adjusted share of runs" : "Share of runs"} ·{" "}
                  {[...new Set(v?.basis?.classes ?? [])].join(", ") || "simulation"} ·{" "}
                  80% interval · {percent(c.lead.low)}–{percent(c.lead.high)}%
                </small>
              )}
            </div>
          ))}
        </>
      )}
      {v?.progress && !v.cannotChoose && (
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

function MapDiagram({ pins, active, choose, chooseEntity, onDraw, expanded, up, words, focusPin = false }: {
  pins: Pin[];
  /** None while the panel shows a record, or something attached to the expanded entity. */
  active?: Pin;
  choose: (id: string) => void;
  chooseEntity?: (pin: Pin) => void;
  /** Says what is on screen, for the legend. */
  onDraw: (drawn: Drawn[]) => void;
  expanded?: Expanded;
  /** Go up one level. An expanded entity has its own way to fold. */
  up?: () => void;
  /** What is drawn, for a screen reader. */
  words?: string;
  focusPin?: boolean;
}) {
  const plane = useRef<HTMLDivElement>(null);
  // What is attached takes the place of the few items drawn here, and of the links on the
  // left. The other entities stay put.
  const at = expanded && pins.find((p) => p.id === expanded.pin);
  const drawn = expanded ? pins.filter((p) => p === at || (p.entity && p.x > 34)) : pins;
  const attached = expanded?.groups.status === "ready" ? expanded.groups.view.flatMap((g) => rows(g, expanded.bodies)) : [];
  useLegend(onDraw, [...pins, ...attached].flatMap((p) => [p.tone === "entity" ? [] : p.tone, "known" in p ? p.known ?? [] : []].flat()));
  const edges = drawn
    .filter((p) => p.id !== "focus")
    .map((child) => ({ child, parent: pins.find((p) => p.id === (child.parent ?? "focus"))! }));
  // A line straight down has room for words only while no "quiet since" stands on it.
  const upright = (p: Pin) => Math.abs(p.x - 48) <= 12;
  const roomBelow = (p: Pin) => p.entity && !p.quiet && !pins.find((q) => q.id === "focus")?.quiet;
  const taken = (inColumn: (x: number) => boolean) => {
    const pin = drawn.find((p) => inColumn(p.x));
    return pin && covers(pin.y, markSize(pin.score ?? 0), !!pin.quiet);
  };
  function fold() {
    // Its cards are about to go, and the focus with them.
    plane.current?.querySelector<HTMLElement>(".km-pin[aria-expanded=true]")?.focus({ preventScroll: true });
    expanded?.fold();
  }
  const leave = expanded ? fold : up;
  const described = useId();
  useEscape(expanded ? undefined : up);
  return (
    <div
      className="km-plane"
      role="group"
      aria-label="Evidence and connections"
      aria-describedby={words && described}
      ref={plane}
      onClick={leave && ((e) => !(e.target as Element).closest("button, .km-group") && leave())}
    >
      {words && <p className="sr-only" id={described}>{words}</p>}
      <div className="km-stage">
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
          {edges.map(({ child: c, parent: p }) => (
            <line
              key={c.id + p.id}
              x1={p.x}
              y1={p.y}
              x2={c.x}
              y2={c.y}
              data-tone={c.tone}
              data-known={c.known}
              data-active={active === c || active === p}
              vectorEffect="non-scaling-stroke"
            />
          ))}
        </svg>
        {!expanded &&
          pins
            .filter((p) => p.relation && (!upright(p) || roomBelow(p)))
            .map((p) => (
              <button
                type="button"
                key={"edge" + p.id}
                className="km-edge"
                title={p.provenance}
                aria-description={p.provenance}
                aria-label={"Show " + p.relation + " · " + p.label}
                onClick={() => choose(p.id)}
                data-upright={upright(p) || undefined}
                style={{ left: (48 + p.x) / 2 + "%", top: (48 + p.y) / 2 + "%" }}
              >
                {p.relation}
              </button>
            ))}
        {drawn.map((p) => (
          <button
            type="button"
            key={p.id}
            className="km-pin"
            autoFocus={p.id === "focus" && focusPin}
            style={{ left: p.x + "%", top: p.y + "%", ...(p.score !== undefined && { "--size": markSize(p.score) + "px" }) } as CSSProperties}
            data-tone={p.tone}
            data-score={p.score}
            data-quiet={p.quiet ? true : undefined}
            title={p.provenance}
            aria-description={[p.quiet, p.provenance].filter(Boolean).join(" ") || undefined}
            aria-label={p.title + " · " + p.label}
            aria-pressed={active === p}
            aria-expanded={p.entity && chooseEntity ? at === p : undefined}
            onClick={() => (p.entity && chooseEntity ? chooseEntity(p) : choose(p.id))}
          >
            <span className="km-dot" aria-hidden="true">
              {p.icon ? <Pixel icon={p.icon} /> : p.symbol}
            </span>
            <span className="km-label" title={p.label}>
              <span>{p.caption ?? p.label}</span>
              <span>{p.compact ?? p.caption ?? p.label}</span>
              {p.quiet && <small>{p.quiet}</small>}
            </span>
          </button>
        ))}
      </div>
      {/* The cards leave room for an entity drawn in their column, and for its "quiet since". */}
      {expanded && <Ring {...expanded} fold={fold} taken={{ left: taken((x) => x < 34), right: taken((x) => x > 66) }} />}
    </div>
  );
}
