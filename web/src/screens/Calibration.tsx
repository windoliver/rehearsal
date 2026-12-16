import { useState } from "react";
import type { CalibrationTrack, Reliability } from "../view";

function ReliabilityChart({ d }: { d: Pick<Reliability, "bins" | "caption"> }) {
  const W = 300, H = 230, L = 56, R = 14, T = 12, B = 40, pw = W - L - R, ph = H - T - B;
  const X = (p: number) => L + (pw * p) / 100;
  const Y = (p: number) => T + ph * (1 - p / 100);
  return (
    <svg className="viz" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`Reliability diagram: observed frequency against stated probability in ${d.bins.length} bins. ${d.caption}`}>
      {[0, 25, 50, 75, 100].map((v) => (
        <g key={v}>
          <line className="g" x1={L} x2={L + pw} y1={Y(v)} y2={Y(v)} />
          <text x={L - 6} y={Y(v) + 3.5} textAnchor="end">
            {v}%
          </text>
          <text x={X(v)} y={T + ph + 15} textAnchor="middle">
            {v}%
          </text>
        </g>
      ))}
      <line className="ax" x1={L} x2={L + pw} y1={Y(0)} y2={Y(0)} />
      <line className="ax" x1={X(0)} y1={Y(0)} x2={X(100)} y2={Y(100)} />
      <text x={L + pw / 2} y={H - 6} textAnchor="middle">
        stated probability
      </text>
      <text x={10} y={T + ph / 2} textAnchor="middle" transform={`rotate(-90 10 ${T + ph / 2})`}>
        came true
      </text>
      <line className="cal-match" x1={X(0)} y1={Y(0)} x2={X(100)} y2={Y(100)} />
      <path className="rel" d={`M${d.bins.map((b) => `${X(b.stated).toFixed(1)} ${Y(b.observed).toFixed(1)}`).join("L")}`} />
      {d.bins.map((b, i) => (
        <circle key={i} className="reldot" cx={X(b.stated)} cy={Y(b.observed)} r={4.5}>
          <title>{`Stated about ${b.stated}%, came true ${b.observed}%, ${b.n} forecasts`}</title>
        </circle>
      ))}
    </svg>
  );
}

const monthName = (month: string) => new Date(month + "-01T00:00:00Z").toLocaleString("en-US", {
  month: "short", year: "numeric", timeZone: "UTC",
});

function Months({ track }: { track: CalibrationTrack }) {
  const [choice, select] = useState("");
  const months = track.months;
  const selected = months.find((m) => m.month === choice) ?? months[months.length - 1];
  const previous = months[months.indexOf(selected) - 1];
  const gap = previous && Math.round((selected.error - previous.error) * 1000) / 10;
  const description = selected.bins.map((b) =>
    `In ${b.n} forecasts averaging ${b.stated}%, the outcome happened ${b.observed}% of the time.`
  ).join(" ");
  return (
    <div className="cal-months">
      <div>
        <h3>{track.question} · {track.count.toLocaleString()} scored</h3>
        <p>If 60% was forecast, did it happen about 6 times in 10? Compare each month to see when the estimates drift.</p>
        <p className="cal-hint">How honest: how far the stated chances were from what happened, in percentage points (the calibration error). How close: the Brier score, which counts a confident miss most. Lower is better for both.</p>
        <div className="cal-row cal-head" aria-hidden="true">
          <span>Made</span><span>Scored</span><span>How honest</span><span>How close</span>
        </div>
        {months.map((m) => (
          <button key={m.month} className="cal-row" type="button" aria-pressed={m === selected} onClick={() => select(m.month)}>
            <b>{monthName(m.month)}</b>
            <span>{m.count.toLocaleString()}<span className="sr-only"> scored</span></span>
            <span className="cal-error">
              <span className="cal-bar" aria-hidden="true"><i style={{ width: (100 * m.error) + "%" }} /></span>
              <span><span className="sr-only">How honest </span>{(100 * m.error).toFixed(1)} points</span>
            </span>
            <span><span className="sr-only">How close </span>{m.brier.toFixed(3)}</span>
          </button>
        ))}
        <div role="status" className="cal-readout">
          <b>{monthName(selected.month)} · {previous
            ? gap === 0 ? "As honest as " + monthName(previous.month)
              : `${Math.abs(gap).toFixed(1)} points ${gap > 0 ? "further off" : "nearer"} than ${monthName(previous.month)}`
            : "First month shown"}</b>
          {selected.bins.slice().reverse().map((b, i) => (
            <div key={i}><b>{b.stated}%</b> forecast → <b>{b.observed}%</b> happened · {b.n.toLocaleString()} {b.n === 1 ? "forecast" : "forecasts"}</div>
          ))}
        </div>
        <p className="cal-hint">Small samples and pending outcomes can change the picture.</p>
      </div>
      <div>
        <ReliabilityChart d={{ bins: selected.bins, caption: description }} />
        <p className="cal-hint">The dashed line marks a perfect match. Below it, forecasts were too high. Above it, they were too low.</p>
      </div>
    </div>
  );
}

export function Calibration({ data, overTime }: { data: Reliability; overTime: boolean }) {
  const [setup, setSetup] = useState("");
  const tracks = data.tracks ?? [];
  const current = tracks.find((t) => t.setup === setup) ?? tracks.find((t) => t.months.length > 1) ?? tracks[0];
  const all = (
    <div className="cal-all">
      <ReliabilityChart d={data} />
      <p className="src">{data.caption}</p>
    </div>
  );
  if (!overTime || !current) return (
    <>
      {all}
      {current && <p className="cal-hint">Monthly comparisons appear when the same question and setup have scored forecasts in two different months.</p>}
    </>
  );
  return (
    <>
      {tracks.length > 1 && (
        <label className="cal-select">Question and setup
          <select value={current.setup} onChange={(e) => setSetup(e.target.value)}>
            {tracks.map((t) => <option key={t.setup} value={t.setup}>{t.question} · {t.setup.slice(0, 8)}</option>)}
          </select>
        </label>
      )}
      <Months key={current.setup} track={current} />
      <details className="cal-details">
        <summary>How to read this comparison</summary>
        <p>Each month groups forecasts by when they were made (UTC). Only scored two-outcome forecasts count. A correction replaces the earlier answer in its original month. The tiles above use the last 30 days by score date.</p>
        <p>How honest averages the absolute gap between the forecast and the observed rate in ten probability ranges, weighted by the number of forecasts. How close averages the squared error of each forecast. Changes in the questions or circumstances can affect both.</p>
        <p>For automatic reply forecasts, the weekly adjustment needs at least 50 earlier scores under the same setup and a range of starting probabilities. Earlier forecasts keep their original values.</p>
        <p>Up to 12 months with scores are shown for each of the three most recently used setups with scores. A new model or question starts a separate history. A calibration refit keeps the same history.</p>
      </details>
      <details className="cal-details">
        <summary>Said versus happened · all time · {data.note}</summary>
        {all}
      </details>
    </>
  );
}
