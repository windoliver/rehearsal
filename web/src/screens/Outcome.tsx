// How a forecast came out, as its Ledger row writes it. Methods shows the same words beside
// the decision that used a point (#193).
import { StateBadge } from "../parts/Badge";
import { Rich } from "../parts/Rich";
import { currencyFormat } from "../parts/money";
import { ledgerValue } from "../stage/story";
import type { LedgerRow, ScoredRow } from "../view";

/** A scored row's words, with a forecast of money written in its currency's format. */
export function settled(r: ScoredRow) {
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

export function Result({ r }: { r: LedgerRow }) {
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
