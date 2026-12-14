import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { interval, names, planFor, resolvePlan, type Plan, type Story } from "./story";
import { H, W, seconds, loadArt, paint, type Art } from "./paint";
import { percent } from "../screens/decision/shared";
import "../styles/stage.css";

function Frame({ art, story, time }: { art: Art; story: Story; time: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const scene = story.scenes[Math.floor(time / seconds)];
  useEffect(() => {
    if (ref.current) paint(ref.current.getContext("2d")!, art, story, time);
  }, [art, story, time]);
  return (
    <figure>
      <canvas ref={ref} width={W} height={H} data-scene={scene.kind} aria-hidden="true" />
      <figcaption>
        <b>{scene.kind === "score" ? scene.title : names[scene.kind] + " · " + scene.title}</b>
        <div>{scene.caption}</div>
        {scene.bars?.map((b, i) => (
          <div key={i}>
            {b.label}
            {scene.kind === "comparison" && " · " + percent(b.share) + "% · " + interval(b) + " · " + b.n + " runs"}
          </div>
        ))}
        {scene.kind === "real" && <div>Forecast · {scene.left}</div>}
      </figcaption>
    </figure>
  );
}

function Player({ source, close }: { source: Story; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [art, setArt] = useState<Art>();
  const [plan, setPlan] = useState<Plan>();
  const [draft, edit] = useState("");
  const [story, setStory] = useState(source);
  const [time, seek] = useState(0);
  const [reduced, reduce] = useState(() => matchMedia("(prefers-reduced-motion: reduce)").matches);
  const [playing, play] = useState(!reduced);
  const [invalid, reject] = useState(false);
  const [changed, mark] = useState(false);
  const [error, report] = useState("");
  const [saving, save] = useState(false);
  const exporting = useRef<AbortController | null>(null);
  const duration = story.scenes.length * seconds;
  const index = Math.floor(time / seconds);
  useEffect(() => {
    const el = dialog.current!;
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    function motion() {
      reduce(media.matches);
      play(false);
    }
    media.addEventListener("change", motion);
    el.showModal();
    let active = true;
    Promise.all([loadArt(el), planFor(source)])
      .then(([assets, initial]) => {
        if (!active) return;
        setArt(assets);
        setPlan(initial);
        edit(JSON.stringify(initial, null, 2));
      })
      .catch(() => {
        if (active) report("Story unavailable. The original result is still on this page.");
      });
    return () => {
      active = false;
      exporting.current?.abort();
      media.removeEventListener("change", motion);
      el.close();
    };
  }, [source]);
  useEffect(() => {
    if (!playing || !art || reduced) return;
    const timer = window.setInterval(() => seek((t) => Math.min(duration - 0.001, t + 0.1)), 100);
    return () => window.clearInterval(timer);
  }, [playing, art, reduced, duration]);
  const ended = time >= duration - 0.001;
  useEffect(() => {
    if (ended) play(false);
  }, [ended]);
  function apply(value: unknown) {
    if (!plan) return;
    try {
      const next = resolvePlan(source, plan, value);
      play(false);
      seek(0);
      setStory(next);
      edit(JSON.stringify(value, null, 2));
      reject(false);
      mark(false);
      report("");
    } catch {
      reject(true);
    }
  }
  async function download() {
    if (!art || saving || invalid || changed) return;
    const task = new AbortController();
    exporting.current = task;
    save(true);
    play(false);
    report("");
    try {
      const { renderGif } = await import("./export");
      const blob = await renderGif(story, art, task.signal);
      task.signal.throwIfAborted();
      const link = document.createElement("a");
      link.href = URL.createObjectURL(blob);
      link.download = "rehearsal.gif";
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 10000);
    } catch {
      if (!task.signal.aborted) report("Could not save the GIF. Try again.");
    } finally {
      if (!task.signal.aborted) save(false);
    }
  }
  return (
    <dialog className="story-dialog" aria-label="Rehearsal story" ref={dialog} onCancel={close}>
      <header>
        <strong>Rehearsal · {duration}s</strong>
        <select
          aria-label="Skin"
          value={story.skin}
          disabled={!plan || saving || changed}
          onChange={(e) => apply({ ...plan, scenes: story.scenes.map((s) => s.kind), skin: e.target.value })}
        >
          <option value="kingdom">Kingdom</option>
          <option value="office">Office</option>
        </select>
        <button className="btn" onClick={close}>
          Close
        </button>
      </header>
      {art &&
        (reduced ? (
          <div className="story-stills">
            {story.scenes.map((s, i) => (
              <Frame key={s.kind} story={story} art={art} time={(i + 0.65) * seconds} />
            ))}
          </div>
        ) : (
          <>
            <Frame story={story} art={art} time={time} />
            <div className="story-controls">
              <button
                className="btn"
                onClick={() => {
                  if (ended) seek(0);
                  play(!playing);
                }}
              >
                {ended ? "Replay" : playing ? "Pause" : "Play"}
              </button>
              {story.scenes.map((s, i) => (
                <button
                  key={s.kind}
                  className="btn"
                  aria-current={index === i ? "step" : undefined}
                  onClick={() => {
                    seek((i + 0.65) * seconds);
                    play(false);
                  }}
                >
                  {names[s.kind]}
                </button>
              ))}
            </div>
          </>
        ))}
      <footer>
        <button className="btn" disabled={!art || changed || invalid || saving} onClick={download}>
          {saving ? "Saving…" : "Save GIF"}
        </button>
        <small>Local file · Includes the names and results shown here.</small>
      </footer>
      {error && <p role="alert">{error}</p>}
      <details
        onToggle={(e) => {
          if (e.currentTarget.open) play(false);
        }}
      >
        <summary>Storyboard</summary>
        <p>
          Keep this result’s revision and scene order. You can switch skins or omit the opening record from a
          comparison.
        </p>
        <textarea
          aria-label="Storyboard JSON"
          rows={5}
          maxLength={2048}
          value={draft}
          disabled={!plan || saving}
          onChange={(e) => {
            edit(e.target.value);
            mark(true);
            reject(false);
          }}
        />
        <button
          className="btn"
          disabled={!plan || saving}
          onClick={() => {
            try {
              apply(JSON.parse(draft));
            } catch {
              reject(true);
            }
          }}
        >
          Apply plan
        </button>
        <button className="btn" disabled={!plan || saving} onClick={() => apply(plan)}>
          Reset
        </button>
        {invalid && <p role="alert">Storyboard does not match this result. Reset to the saved facts.</p>}
      </details>
    </dialog>
  );
}

export function StoryButton({ story, children }: { story: Story; children?: ReactNode }) {
  const [snapshot, open] = useState<Story>();
  const launcher = useRef<HTMLButtonElement>(null);
  function close() {
    open(undefined);
    requestAnimationFrame(() => launcher.current?.focus({ preventScroll: true }));
  }
  const score = children !== undefined;
  // Do not export a stale preview after a correction, a refresh or a new choice.
  const current = snapshot && JSON.stringify(snapshot) === JSON.stringify(story);
  useEffect(() => {
    if (snapshot && !current) open(undefined);
  }, [snapshot, current]);
  return (
    <>
      <button
        ref={launcher}
        type="button"
        className={score ? "story-score" : "btn story-watch"}
        aria-label={score ? "Watch outcome · " + story.scenes[0].title + " · " + story.scenes.at(-1)?.title : undefined}
        title={score ? "Watch forecast and outcome" : undefined}
        onClick={() => open(story)}
      >
        {children ?? "Watch comparison"}
      </button>
      {snapshot && current && createPortal(<Player source={snapshot} close={close} />, document.body)}
    </>
  );
}
