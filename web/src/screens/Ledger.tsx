import { StoryButton } from "../stage/Stage";
import { ledgerStory, ledgerValue } from "../stage/story";
import { Calibration } from "./Calibration";
import { SpotCheck } from "./decision/Library";
import { Component, useCallback, useState, type ReactNode } from "react";
import type { ForecastGuidance, ForecastPage, Forecasts, LedgerRow, LedgerView, Panel as PanelState, Said, ScoredRow } from "../view";
import { isLive, pick, served, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Buttons, Head } from "../app/common";
import { date } from "../time";
import { Card, Panel } from "../parts/Panel";
import { StateBadge } from "../parts/Badge";
import { Table } from "../parts/Table";
import { Figures } from "../parts/Lists";
import { Rich } from "../parts/Rich";
import { currencyFormat, moneyRange } from "../parts/money";
import { isTime, range } from "./decision/shared";

/** What a forecast said, in its answer shape: a probability, or a range. A time is in words. */
function said(s: Said) {
  if (s.shape === "outcomes") return `${s.p}%`;
  if (s.shape === "decimal") return moneyRange(s.lo, s.hi, s.unit);
  if (isTime(s.unit)) return range(s.lo, s.hi, s.unit);
  return s.lo === s.hi ? `${s.lo} ${s.unit}` : `${s.lo} to ${s.hi} ${s.unit}`;
}

/** A scored row's words, with a forecast of money written in its currency's format. */
function settled(r: ScoredRow) {
  const { money, outcome, score, baseline } = r;
  if (!money) return {
    outcome: ledgerValue(r.said, outcome),
    score: ledgerValue(r.said, score),
    baseline: baseline && ledgerValue(r.said, baseline),
  };
  const write = currencyFormat(money.unit);
  return {
    outcome: write(money.outcome),
    score: money.score ? write(money.score) : score,
    measures: money.score && "weighted miss, lower is better",
    baseline: money.best && `best baseline ${write(money.best.score)} (${money.best.name})`,
  };
}

function emptyForecasts(guide?: ForecastGuidance): string {
  if (guide?.state === "historical") {
    return "Only historical forecasts were recorded. They count toward backtests and stay out of live scores. For a live forecast, add new sent mail before the reply window closes.";
  }
  if (guide?.state !== "empty") return "No forecasts yet. Each prediction is written here before its answer is known.";
  const { messages, setup } = guide;
  const pack = served("world")
    ? "No pack in this folder opens reply forecasts from mail. To enable them, add a compatible pack in World before importing new mail."
    : "No pack in this folder forecasts replies. Pack setup is unavailable in this version.";
  if (messages !== "sent") {
    const next = messages === "none"
      ? "No messages are stored yet. In Sources, enter your email addresses and choose a new export that includes sent mail."
      : "Messages were imported, but none were recognized as sent by you. Enter your email addresses in Sources before your next import of new mail.";
    return setup === "noPack" ? `${next}\n${pack}` : next;
  }
  if (setup === "noPack") return `Sent messages recognized. ${pack} You can review your import in Sources.`;
  if (setup === "noRecipient") {
    if (served("world")) return "Sent messages recognized. No recipient matches a person modeled for replies. Check the person’s address and pack in World before importing new mail.";
    return "Sent messages recognized. No recipient matches a person modeled for replies. Recipient setup is unavailable in this version. You can review your import in Sources.";
  }
  const known = setup === "available" ? "A recipient matches the current setup." : "Sent messages recognized.";
  return `${known} The stored records don’t show why no live forecast opened. Review your sources and their scope.`;
}

function Result({ r }: { r: LedgerRow }) {
  if (r.result === "open") return <StateBadge badge={{ text: "Open", tone: "neutral" }} />;
  if (r.result === "void") return <span className="src">{r.reason}</span>;
  const mark =
    r.result === "yes" ? (
      <svg viewBox="0 0 14 14" aria-hidden="true">
        <path className="yes" d="M2.5 7.5l3 3 6-7" />
      </svg>
    ) : r.result === "no" ? (
      <svg viewBox="0 0 14 14" aria-hidden="true">
        <path className="no" d="M3 3l8 8M11 3l-8 8" />
      </svg>
    ) : null;
  return (
    <>
      <span className="res">
        {mark}
        {settled(r).outcome}
      </span>
      {r.outcomeNote && <small><Rich value={r.outcomeNote} /></small>}
    </>
  );
}

type Go = (through?: number) => void;

function Paging({ page, go, bottom = false }: { page: ForecastPage; go: Go; bottom?: boolean }) {
  const { through, total, size } = page;
  const start = total - through + 1;
  const end = Math.min(total, start + size - 1);
  const button = (label: string, disabled: boolean, target?: number) => (
    <button type="button" className="btn btn-s" aria-disabled={disabled} onClick={() => {
      if (disabled) return;
      go(target);
      if (bottom) {
        const top = document.getElementById("forecast-pages");
        top?.querySelector<HTMLButtonElement>(`[data-move="${label}"]`)?.focus({ preventScroll: true });
        top?.scrollIntoView({ block: "start" });
      }
    }} data-move={label}>{label}</button>
  );
  return (
    <nav className="forecast-pages" id={bottom ? undefined : "forecast-pages"} aria-label={bottom ? "More forecasts" : "Forecast pages"}>
      <span aria-live={bottom ? "off" : "polite"}>{start.toLocaleString()}–{end.toLocaleString()} of {total.toLocaleString()} forecasts</span>
      <div className="actions">
        {button("Newest", through === total)}
        {button("Newer", through === total, through + size >= total ? undefined : through + size)}
        {button("Older", through <= size, through - size)}
        {button("Oldest", through <= size, (through - 1) % size + 1)}
      </div>
    </nav>
  );
}

/** The standalone fixtures have no server to page them. Count a correction and
 * the resolution(s) below it as one forecast, just as the live route does. */
function fixturePage(rows: LedgerRow[], cursor?: number): Forecasts {
  const size = 50;
  if (rows.length <= size) return { rows };
  const starts: number[] = [];
  rows.forEach((r, i) => {
    if (!("superseded" in r && r.superseded)) starts.push(i);
  });
  const total = starts.length;
  const through = cursor ?? total;
  const start = total - through;
  return { rows: rows.slice(starts[start], starts[start + size]), page: { through, total, size } };
}

type Anchor = { row: Element; top: number } | null;

/** A correction above the viewport can change row heights. Measure just before
 * React updates the table so a slow response never undoes a scroll while waiting. */
class KeepPosition extends Component<{ through?: number; children: ReactNode }> {
  getSnapshotBeforeUpdate(previous: Readonly<{ through?: number }>): Anchor {
    if (!previous.through || previous.through !== this.props.through) return null;
    for (const row of document.querySelectorAll(".led tbody tr")) {
      const { top, bottom } = row.getBoundingClientRect();
      if (bottom > 0) return top < window.innerHeight ? { row, top } : null;
    }
    return null;
  }

  componentDidUpdate(_: unknown, __: unknown, anchor: Anchor) {
    if (anchor?.row.isConnected && window.scrollY > 0) {
      window.scrollBy(0, anchor.row.getBoundingClientRect().top - anchor.top);
    }
  }

  render() {
    return this.props.children;
  }
}

export function ForecastTable({ data, through, go }: { data: Forecasts; through?: number; go: Go }) {
  const { rows, page } = data.page ? data : fixturePage(data.rows, through);
  const pages = page && (page.total > page.size || page.through < page.total) ? page : null;
  return (
    <KeepPosition through={page?.through}>
      {pages && <Paging page={pages} go={go} />}
      <Table className={pages ? "led paged" : "led"} label="Forecasts" head={["Forecast", { label: "Said", className: "num" }, "Due", "Result", { label: "Score", className: "num" }, "What changed"]}>
        {rows.map((r, i) => {
          const story = ledgerStory(r);
          const scored = r.result !== "open" && r.result !== "void";
          const words = scored ? settled(r) : undefined;
          return (
            <tr key={r.rowKey ?? i} className={scored && r.superseded ? "was" : undefined}>
              <td>
                {r.text}
                {r.context && <span className="src"> {r.context}</span>}
                {scored && r.correction && (
                  <>
                    {" "}
                    <span className="tag">correction</span>
                  </>
                )}
              </td>
              <td className="p">{said(r.said)}</td>
              <td>{date(r.due)}</td>
              <td>
                <Result r={r} />
              </td>
              <td className="p" data-score="">
                {scored && r.superseded ? <s>{words?.score}</s> : story ? <StoryButton story={story}>{words?.score}</StoryButton> : words?.score}
                {words?.measures && <small>{words.measures}</small>}
                {words?.baseline && <small>{words.baseline}</small>}
              </td>
              <td>{scored ? r.changed : ""}</td>
            </tr>
          );
        })}
      </Table>
      {pages && <Paging page={pages} go={go} bottom />}
    </KeepPosition>
  );
}

export function Ledger({ which }: { which: string }) {
  const [request, setRequest] = useState<{ through?: number }>({});
  const go: Go = (through) => setRequest({ through });
  const query = useCallback((last?: LedgerView) => {
    const panel = last?.panels.forecasts;
    const page = panel?.status === "ready" ? panel.data.page : undefined;
    // Follow the head until the reader moves into the table or to an older page.
    const scrolled = (document.querySelector(".led")?.getBoundingClientRect().top ?? 0) < 0;
    const through = page && (page.through < page.total || scrolled) ? page.through : request.through;
    return through ? `?through=${through}` : "";
  }, [request]);
  const vs = useView<LedgerView>("ledger", undefined, which, isLive() ? query : undefined);
  const p = <T,>(f: (v: LedgerView) => PanelState<T>) => pick(vs, f);
  const forecasts = p((v) => v.panels.forecasts);
  const guide = forecasts.status === "ready" ? forecasts.data.guidance : undefined;
  const needsSetup = guide?.state === "empty" && (guide.setup === "noPack" || guide.setup === "noRecipient");
  const reliability = p((v) => v.panels.reliability);
  const overTime = reliability.status === "ready" && reliability.data.tracks?.some((t) => t.months.length > 1);
  const chart = (
    <Panel id="ledger.reliability" title={overTime ? "Calibration over time" : "Said versus happened"}
      heading={(d) => ({ note: overTime ? "By month made · UTC" : d.note })} panel={reliability} isEmpty={(d) => d.bins.length === 0}
      empty="Nothing to plot until forecasts are scored.">
      {(d) => <Calibration data={d} overTime={!!overTime} />}
    </Panel>
  );
  return (
    <Frame vs={vs} title="Ledger" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="Ledger"
        summary={vs.status === "failed" ? `Could not load this screen. ${vs.error}` : "Every prediction the app makes is written down before the answer is known, then scored when the answer arrives."}
        actions={
          isLive() ? (
            <a className="btn" href="/export/ledger.csv" download="ledger.csv">
              Export CSV
            </a>
          ) : (
            <Btn action={{ label: "Export CSV" }} />
          )
        }
      />
      <div className="stack">
        <Panel id="ledger.tiles" title="Scores at a glance" bare className="tiles" panel={p((v) => v.panels.tiles)} isEmpty={(d) => d.tiles.length === 0} empty={isLive() ? "No live forecasts to score yet." : "No forecast has been written yet."}>
          {(d) =>
            d.tiles.map((t) => (
              <Card key={t.label} className="tile">
                <span>{t.label}</span>
                <b>{t.value}</b>
                <small><Rich value={t.note} /></small>
              </Card>
            ))
          }
        </Panel>
        {overTime && chart}
        <Panel
          id="ledger.forecasts"
          title="Forecasts"
          note={guide ? (
            <span className="actions">
              {needsSetup && served("world") && <Btn action={{ label: "Open World", href: "/world" }} small />}
              <Btn action={{ label: "Open Sources", href: "/sources" }} small />
            </span>
          ) : "newest first"}
          flush
          panel={forecasts}
          isEmpty={(d) => d.rows.length === 0}
          empty={emptyForecasts(guide)}
        >
          {(d) => (
            <>
              <ForecastTable data={d} through={request.through} go={go} />
              {guide?.state === "awaitingReply" && (
                <p className="panel-f src" style={{ margin: 0 }}>
                  Waiting for a reply. When you have newer mail, add it in Sources to check for a response.
                </p>
              )}
            </>
          )}
        </Panel>
        <div className={overTime ? "stack" : "two"}>
          {!overTime && chart}
          <div className="stack">
            <Panel id="ledger.detection" title="How your choice was detected" panel={p((v) => v.panels.detection)} isEmpty={(d) => !d.text} empty="No choice has been detected from your messages yet.">
              {(d) => <p style={{ fontSize: "var(--t-sm)", margin: 0 }}><Rich value={d.text} /></p>}
            </Panel>
            {isLive() && served("today") ? <SpotCheck /> : <Panel id="ledger.judge" title="Review a reply" note="Check 1 in 20 automatically interpreted replies" panel={p((v) => v.panels.judge)} isEmpty={(d) => !d.reading} empty="No replies need a review.">
              {(d) => (
                <>
                  <p style={{ fontSize: "var(--t-sm)", margin: "0 0 6px" }}>{d.reading}</p>
                  {d.quote && (
                    <p style={{ fontSize: "var(--t-sm)", margin: "0 0 10px" }}>
                      <q className="ev">{d.quote}</q>
                    </p>
                  )}
                  <Buttons labels={d.answers} />
                  {d.figures.length > 0 && (
                    <>
                      <div className="hr" />
                      <Figures figures={d.figures} />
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
