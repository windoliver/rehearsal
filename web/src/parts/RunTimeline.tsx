import { cloneElement, useEffect, useState, type ReactElement, type ReactNode } from "react";

/** The highlight and the scene share one clock. Playback never edits the fork point. */
export function RunTimeline({ children, scene }: {
  children: ReactElement<{ "aria-current"?: "step" }>[];
  scene?: (through: number) => ReactNode;
}) {
  const [cursor, move] = useState(-1);
  const [playing, play] = useState(false);
  const last = children.length - 1;
  const index = Math.min(cursor, last);
  const active = playing && index < last;
  const visible = scene && index < 0 ? last : index;
  useEffect(() => {
    if (!active) return;
    const timer = window.setTimeout(() => {
      move(index + 1);
      if (index + 1 >= last) play(false);
    }, 2400);
    return () => window.clearTimeout(timer);
  }, [active, index, last]);
  function seek(i: number) {
    play(false);
    move(i);
  }
  return (
    <>
      {scene?.(visible + 1)}
      {last > 0 && (
        <div className="run-player" role="group" aria-label="Timeline playback">
          <button type="button" className="btn" onClick={() => {
            if (index < 0 || index >= last) move(0);
            play(!active);
          }}>
            {active ? "Pause playback" : visible === last ? (scene ? "Replay run" : "Replay steps") : index < 0 ? "Play steps" : "Resume playback"}
          </button>
          <button type="button" className="btn" disabled={visible <= 0} onClick={() => seek(visible - 1)}>Previous step</button>
          <button type="button" className="btn" disabled={visible >= last} onClick={() => seek(visible + 1)}>Next step</button>
          {scene && active && <button type="button" className="btn" onClick={() => seek(last)}>Skip to result</button>}
          <span aria-live="polite">{index < 0 ? children.length + " steps" : "Step " + (index + 1) + " of " + children.length}</span>
        </div>
      )}
      <ol className="tl" data-playing={active}>
        {children.map((child, i) => cloneElement(child, { "aria-current": index === i ? "step" : undefined }))}
      </ol>
    </>
  );
}
