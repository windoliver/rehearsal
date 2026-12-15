import type { CSSProperties } from "react";
import type { Paths } from "./Compare";
import "../../styles/story-scene.css";

type Phase = "practice" | "ready" | "outbound" | "reply" | "spread" | "arrived" | "idle";
type Spread = { samples: number; failed: number; spread: { count: number; means: string }[] };
const timing = (start: number) => ({ "--start": start + "ms" } as CSSProperties);

// Each sheet holds four 64px poses in each direction. Only the speaker moves
// through the gesture. The labels identify roles, never a person's likeness.
function Actor({ role, acting }: { role: "you" | "model" | "operator"; acting: boolean }) {
  return (
    <span className="story-actor" data-actor={role} data-acting={acting} aria-hidden="true">
      <img src={`/pixel/${role}.png`} alt="" width="256" height="128" />
    </span>
  );
}

// The pictures are fictional scenery. No name, draft, model output or record
// leaves the browser to generate them. Only the visible turn drives the scene.
export function StoryScene({ phase, title, field = false, result }: {
  phase: Phase; title: string; field?: boolean; result?: Spread;
}) {
  const cells = result?.spread.flatMap((r, i) => Array<number>(r.count).fill(i)) ?? [];
  const moving = phase === "outbound" || phase === "reply" || phase === "arrived";
  const groups = result?.spread.filter(r => r.count).map(r => r.count + " " + r.means);
  return (
    <div className="story-scene" data-place={field ? "field" : "city"} data-phase={phase}
      role="img" aria-label={[title, ...(groups ?? []), result?.failed ? result.failed + " failed" : ""].filter(Boolean).join(". ")}>
      <img className="story-backdrop" src={field ? "/pixel/field-relay.png" : "/pixel/river-chat.png"} alt="" />
      {field ? (
        <Actor role="operator" acting={phase === "outbound"} />
      ) : (
        <>
          {phase !== "practice" && <Actor role="model" acting={phase === "reply"} />}
          <Actor role="you" acting={phase === "outbound"} />
        </>
      )}
      <svg aria-hidden="true" viewBox="0 0 600 200" preserveAspectRatio="none">
        {[[151,65],[194,27],[405,34],[437,76],[370,64]].map(([x,y], i) => (
          <path key={i} className="story-star" style={timing(i * 255)} d={`M${x} ${y} h2 v-2 h2 v2 h2 v2 h-2 v2 h-2 v-2 h-2Z`} />
        ))}
        {moving && (
          <g key={phase}>
            <path className="story-trail" d="M112 110 Q300 40 488 110"/>
            <g className="story-packet">
              <rect x="-15" y="-11" width="30" height="22" rx="2" fill="var(--story-outline)"/>
              <path d="M-12 -8H12V8H-12Z" fill={field ? "var(--story-packet)" : "var(--story-envelope)"}/>
              {field ? (
                <path fill="var(--story-fold)" d="M-8 1h4v4h-4zM-2 -2h4v7h-4zM4 -5h4V5H4z"/>
              ) : (
                <path d="M-12 -7L0 2 12 -7" stroke="var(--story-fold)" strokeWidth="2" fill="none"/>
              )}
            </g>
          </g>
        )}
      </svg>
      <div className="story-title">{title}</div>
      <div className="story-ends" aria-hidden="true">
        <span>{field ? "Station" : phase === "practice" ? "" : "Model"}</span>
        <span>{field ? "Relay" : "You"}</span>
      </div>
      {result && (
        <div className="reply-lights" aria-hidden="true">
          {cells.map((group,i) => <i key={i} data-sample={group} style={timing(i * 42)}/>)}
          {Array.from({length: result.failed}, (_,i) => <i key={"failed"+i} data-sample="failed"/>)}
        </div>
      )}
    </div>
  );
}

// These are counts from complete paths, before any historical calibration.
// Preserve every path's hit count rather than rounding a displayed probability.
export function RunMatrix({ paths, outcome }: { paths: Paths; outcome: string }) {
  const n = paths.groups.reduce((sum, g) => sum + g.runs, 0);
  if (!n || n > 200) return null;
  const hits = paths.groups.reduce((sum, g) => sum + Math.round(g.lead * g.runs), 0);
  const label = hits + " of " + n + " completed runs";
  return (
    <div role="img" className="run-matrix" aria-label={outcome + " in " + label + " before adjustment"}>
      <div aria-hidden="true">
        {Array.from({ length: n }, (_, i) => (
          <i key={i} data-result={i < hits ? "hit" : "other"} style={timing(Math.round(1250 * i / n))}/>
        ))}
      </div>
      <small>{outcome} · {hits} of {n} runs</small>
    </div>
  );
}
