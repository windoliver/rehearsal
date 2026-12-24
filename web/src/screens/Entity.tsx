import { Link } from "../app/Link";
import { Brief } from "./Brief";
import { Insights } from "./Insights";
import { RecordIdentifiers } from "./RecordIdentifiers";
import { ConfirmedStatuses } from "./Drafted";
import { Relationship, shortLabel } from "./Connections";
import { served } from "../data/source";
import { useState, type CSSProperties, type ReactNode } from "react";
import type { EntityView, Panel as PanelState } from "../view";
import { useIntake } from "./intake";
import { useForget } from "./erase";
import { isLive, pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { day } from "../time";
import { Btn, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { GroundingBadge, StateBadge } from "../parts/Badge";
import { Table } from "../parts/Table";
import { Avatar, Figures, ItemList } from "../parts/Lists";
import { Rich } from "../parts/Rich";

/** Corrects the name and the description, rebuilds the card or forgets the person. */
function Manage({ entity, view: v, children }: { entity: string; view: EntityView; children: ReactNode }) {
  const { act, busy, notice } = useIntake();
  return (
    <details className="history">
      <summary>Manage card</summary>
      <div className="manage">
        <form
          className="interview"
          key={JSON.stringify([v.name, v.about])}
          onSubmit={(e) => {
            e.preventDefault();
            void act("describe", { entity, ...Object.fromEntries(new FormData(e.currentTarget)) });
          }}
        >
          <label>
            Name
            <input name="name" required defaultValue={v.name} />
          </label>
          <label>
            Description
            <input name="about" defaultValue={v.about} />
          </label>
          <div className="actions">
            <button className="btn" disabled={busy}>Save name and description</button>
          </div>
        </form>
        {notice}
        <div className="actions">
          <button type="button" className="btn" disabled={busy} onClick={() => act("rebuild", { entity })}>Rebuild card</button>
          {children}
        </div>
      </div>
    </details>
  );
}

export function Entity({ which, entity }: { which: string; entity: string }) {
  const live = isLive();
  const intake = useIntake();
  const { act, busy, notice } = intake;
  // A saved edit keeps its form until the card shows it, so the old words never come back.
  const [editing, edit] = useState<{ id: string; saved?: { when: string; then: string } }>();
  const vs = useView<EntityView>("entity", live ? entity : undefined, which);
  const p = <T,>(f: (v: EntityView) => PanelState<T>) => pick(vs, f);
  const v = vs.status === "ready" ? vs.view : null;
  const title = v?.name ?? "Entity card";
  const label = live && v?.kind === "person" ? shortLabel(title) : title;
  const forget = useForget(entity, title);
  const nonPerson = live && v && v.kind !== "person";
  const between = p((x) => x.panels.between);
  const showBetween = !nonPerson || between.status !== "ready" || between.data.figures.length > 0;
  if (forget.gone)
    return (
      <Frame vs={vs} title="Entity card">
        <Head title="Entity card" summary="This card was erased." actions={served("world") && <Link href="/world">Open World</Link>} />
        <div className="stack">{forget.dialog}</div>
      </Frame>
    );
  return (
    <Frame vs={vs} title={title} settings={v?.settings}>
      <Head
        title={label}
        lead={v ? <Avatar person={{ initials: v.initials, name: v.name }} large /> : undefined}
        summary={summaryOf(
          vs.status,
          () =>
            v && (
              <>
                <span className="tag">{v.kind}</span> {label!==title && <>{title} · </>}{v.summary}
                {live && v.overview && [...new Set(v.modelled.map(m=>m.grounding))].map(g => <span key={g}> · <GroundingBadge grounding={g}/></span>)}
                {(!live || !v.overview) && v.modelled.map((m) => (
                  <span key={m.part}>
                    {" · "}
                    {m.part}: <GroundingBadge grounding={m.grounding} />
                  </span>
                ))}
              </>
            ),
          vs.status === "failed" ? vs.error : undefined,
        )}
        actions={
          <>
            {live && served("world") && <Link href={"/world?focus="+encodeURIComponent(entity)}>Open map</Link>}
            {live && served("rehearse") && v?.kind === "person" && <Btn action={{ label: "Rehearse", href: "/chat/" + encodeURIComponent(entity) }} />}
            {!live && <>
              <Btn action={{ label: "Rebuild card" }} />
              <Btn action={{ label: "Forget this person" }} />
            </>}
          </>
        }
      />
      <div className="stack">
        {notice}
        {live && forget.dialog}
        {live && v?.overview && (
          <div className="insight">
            <Brief view={v} heading="h2" wrong={(id) => (
              <button type="button" className="btn btn-s" disabled={busy} onClick={() => act("ignore", { id })}>Not right</button>
            )} />
          </div>
        )}
        {live && v?.overview && <Insights key={"insights-"+entity} view={v} intake={intake} />}
        {live && !!v?.overview?.statuses?.length && <ConfirmedStatuses statuses={v.overview.statuses} />}
        {live && v?.overview && <RecordIdentifiers key={"identifiers-"+entity} overview={v.overview} act={act} busy={busy} />}
        {live && v?.overview && <Relationship key={entity} overview={v.overview} name={title} person={v.kind==="person"} intake={intake} />}
        <Panel id="entity.beliefs" title="What the model believes" heading={(d) => ({ note: d.note })} flush panel={p((x) => x.panels.beliefs)} isEmpty={(d) => d.rows.length === 0} empty={nonPerson ? "No beliefs recorded yet." : live ? "No beliefs yet. Review an observation to add one." : "No beliefs yet. They are written once enough messages are read."}>
          {(d) => (
            <>
              <Table className={live ? "beliefs live-beliefs" : "beliefs"} label="Beliefs" head={["When", live ? "Then" : "Then she", "Confidence", "Evidence", "Last seen", "State", ...(live ? ["Actions"] : [])]}>
                {d.rows.map((b) => (
                  b.id && b.id === editing?.id && !(editing.saved?.when === b.when && editing.saved.then === b.then) ?
                  <tr key={b.id}><td colSpan={7}>
                    <form className="interview" onSubmit={async (e) => {
                      e.preventDefault();
                      const data = new FormData(e.currentTarget);
                      const said = { when: String(data.get("when")), then: String(data.get("then")) };
                      if (await act("edit", { id: b.id, entity, ...said })) edit((now) => now && now.id === b.id ? { ...now, saved: said } : now);
                    }}>
                      <label>When<input name="when" required autoFocus defaultValue={b.when} /></label>
                      <label>Then<input name="then" required defaultValue={b.then} /></label>
                      <div className="actions">
                        <button className="btn btn-p" type="submit" disabled={busy || !!editing.saved}>Save</button>
                        <button className="btn" type="button" onClick={() => edit(undefined)}>Cancel</button>
                      </div>
                    </form>
                  </td></tr> :
                  <tr key={b.id ?? b.when}>
                    <td>{b.when}</td>
                    <td>{b.then}</td>
                    <td className="num">
                      <span className="conf" aria-hidden="true" style={{ "--v": Math.round(b.confidence * 100) } as CSSProperties}>
                        <i />
                      </span>
                      {b.confidence.toFixed(2)}
                    </td>
                    <td>{b.citations?.length ? <details><summary>{b.evidence}</summary>{b.citations.map((c, n) => <p key={n}><Rich value={c} /></p>)}</details> : b.evidence}</td>
                    <td>{day(b.lastSeen)}</td>
                    <td>
                      <StateBadge badge={b.state} />
                    </td>
                    {b.id && <td><div className="actions">
                      {b.old && <button type="button" className="btn btn-s" disabled={busy} onClick={() => act("observe", { entity, when: b.when, then: b.then })}>Still true</button>}
                      <button type="button" className="btn btn-s" disabled={busy} onClick={() => edit({ id: b.id! })}>Edit</button>
                      <button type="button" className="btn btn-s" disabled={busy} onClick={() => act("delete", { entity, id: b.id })}>Delete</button>
                    </div></td>}
                  </tr>
                ))}
              </Table>
              <div className="panel-f">
                {d.quote && (
                  <p style={{ margin: "0 0 6px" }}>
                    <q className="ev">{d.quote.text}</q> <span className="src">{d.quote.source}</span>
                  </p>
                )}
                <p className="src" style={{ margin: 0 }}>
                  {d.footnote}
                </p>
                {!!d.untested?.count && <p className="src" style={{ margin: "8px 0 0" }}>
                  <b>{d.untested.count} untested.</b> {d.untested.text}
                </p>}
              </div>
            </>
          )}
        </Panel>
        {(!live || !v || v.panels.goals.status !== "ready" || v.panels.goals.data.items.length > 0) && <Panel id="entity.goals" title="Stated goals" note={nonPerson ? undefined : live ? "in their own words · dated" : "in her words, with dates · never guessed"} panel={p((x) => x.panels.goals)} isEmpty={(d) => d.items.length === 0} empty={live ? "No stated goals yet." : "No goal stated in her own words yet. Goals are never guessed."}>
          {(d) => <ItemList items={d.items.map((g) => ({ title: g.title, detail: [{ quote: g.quote }, " ", ...(typeof g.source === "string" ? [g.source] : g.source)] }))} />}
        </Panel>}
        <details className="history" open={!live || !!nonPerson}>
        <summary>Measures and change history</summary>
        <div className="stack">
        <Panel id="entity.changes" title="Change log" note="automatic unless marked" panel={p((x) => x.panels.changes)} isEmpty={(d) => d.items.length === 0} empty="Nothing has changed on this card yet.">
          {(d) => <ItemList items={d.items} />}
        </Panel>
        <div className={nonPerson ? "stack" : "three"}>
          <Panel id="entity.communicates" title={live ? "Measured figures" : "How she communicates"} note={live ? undefined : "measured"} panel={p((x) => x.panels.communicates)} isEmpty={(d) => d.figures.length === 0} empty="Nothing measured yet: no messages are read.">
            {(d) => {
              const top = d.hours.map((h, i) => [h, i] as const).sort((a, b) => b[0] - a[0]).slice(0, 3).map(([, i]) => `${String(i).padStart(2, "0")}:00`);
              return (
                <>
                  <Figures figures={d.figures} />
                    {d.hours.some((h) => h > 0) && <>
                  <div className="hours" role="img" aria-label={`Share of messages by hour of day. Busiest hours: ${top.join(", ")}.`}>
                    {d.hours.map((h, i) => (
                      <i key={i} style={{ "--v": h } as CSSProperties} />
                    ))}
                  </div>
                  <div className="hours-ax" aria-hidden="true">
                    <span>00</span>
                    <span>06</span>
                    <span>12</span>
                    <span>18</span>
                    <span>23</span>
                  </div>
                  <p className="src" style={{ margin: "6px 0 0" }}>
                      {live ? "Taller bars show busier hours (UTC)." : "Taller and darker = more of her messages sent in that hour."}
                  </p></>}
                </>
              );
            }}
          </Panel>
          {showBetween && <Panel id="entity.between" title="Between you" panel={between} isEmpty={(d) => d.figures.length === 0} empty="Nothing counted between you yet.">
            {(d) => <Figures figures={d.figures} />}
          </Panel>}
          {!nonPerson && <Panel id="entity.fidelity" title="Fidelity" heading={(d) => ({ note: d.note })} panel={p((x) => x.panels.fidelity)} isEmpty={(d) => d.figures.length === 0} empty="Not tested yet: a person needs 300 replies before the backtest runs.">
            {(d) => <Figures figures={d.figures} />}
          </Panel>}
        </div>
        </div>
        </details>
        {live && v && <Manage entity={entity} view={v}>{v.kind === "person" && forget.button}</Manage>}
      </div>
    </Frame>
  );
}
