// Package 6.3 on the screens: erasure asks twice and shows what will go. The first
// press asks the server what would go and gets a token for exactly that; the second
// sends the token back, and the server erases only if nothing changed in between. The
// routes are the ones `rehearsal forget`, `purge` and `wipe` use (crates/server/src/
// privacy_routes.rs).
import { useEffect, useRef, useState, type RefObject } from "react";

/** POST `body` to `url`; the server's `error`, in words, if it refuses. */
export async function post<T>(url: string, body: unknown = {}): Promise<T> {
  const res = await fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  const reply = (await res.json().catch(() => null)) as { error?: unknown } | null;
  if (!res.ok) {
    const said = (typeof reply?.error === "string" ? reply.error : `the server answered ${res.status}`).replace(/\.$/, "");
    throw new Error(`${said[0].toUpperCase()}${said.slice(1)}.`);
  }
  return reply as T;
}

/** What the first ask gets back: what will go, and the token for the second. */
export type Asked = { lines: string[]; token: string; empty?: boolean };

/** The second ask: what will go, and two buttons. */
export function AskTwice({
  id,
  question,
  lines,
  keep,
  go,
  keepRef,
  onKeep,
  onGo,
  busy = false,
}: {
  id: string;
  question: string;
  lines: string[];
  keep: string;
  go: string;
  keepRef: RefObject<HTMLButtonElement | null>;
  onKeep: () => void;
  onGo: () => void;
  busy?: boolean;
}) {
  // Asked, the safe answer has the focus.
  useEffect(() => keepRef.current?.focus(), [keepRef]);
  return (
    <div className="ask-twice" role="alertdialog" aria-labelledby={`${id}-q`} aria-describedby={`${id}-what`}>
      <p id={`${id}-q`} style={{ margin: 0 }}>
        <b>{question}</b>
      </p>
      <ul id={`${id}-what`}>
        {lines.map((x) => (
          <li key={x}>{x}</li>
        ))}
      </ul>
      <div className="actions">
        <button ref={keepRef} className="btn btn-s" type="button" onClick={onKeep}>
          {keep}
        </button>
        <button className="btn btn-s" type="button" disabled={busy} onClick={onGo}>
          {go}
        </button>
      </div>
    </div>
  );
}

/** One request at a time, and what came of it, in words. */
export function useErase() {
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<{ text: string; failed: boolean } | null>(null);
  async function run(f: () => Promise<string | null>) {
    if (busy) return;
    setBusy(true);
    setNote(null);
    try {
      const text = await f();
      if (text) setNote({ text, failed: false });
    } catch (e) {
      setNote({ text: e instanceof Error ? e.message : "The server did not answer.", failed: true });
    } finally {
      setBusy(false);
    }
  }
  return {
    busy,
    run,
    note: note && (
      <p className="done-note" role={note.failed ? "alert" : "status"}>
        {note.text}
      </p>
    ),
  };
}

/** "Forget this person" on the Entity card: the operation `rehearsal forget` runs. */
export function useForget(entity: string, name: string) {
  const forget = useForgetting();
  return {
    /** Erased from here: the card is gone, and the note says what came of it. */
    gone: forget.gone === entity,
    button: forget.button(entity, name, "Forget this person", "btn"),
    dialog: (
      <>
        {forget.dialog(entity)}
        {forget.note}
      </>
    ),
  };
}

/**
 * The same erase for any of several entities, one asked at a time: a button for each, the
 * second ask under the one asked, and one note that stays after the entity has gone.
 */
export function useForgetting() {
  const { busy, run, note } = useErase();
  const [asked, setAsked] = useState<(Asked & { entity: string; name: string }) | null>(null);
  const [gone, setGone] = useState<string>();
  const open = useRef<HTMLButtonElement | null>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const close = () => {
    setAsked(null);
    setTimeout(() => open.current?.focus());
  };
  return {
    note,
    gone,
    button: (entity: string, name: string, label: string, className: string) => (
      <button
        type="button"
        className={className}
        disabled={busy}
        aria-expanded={asked?.entity === entity}
        onClick={(e) => {
          open.current = e.currentTarget;
          run(async () => {
            const plan = await post<Asked>("/privacy/forget/plan", { person: entity });
            if (plan.empty) return `Nothing of ${name} is stored.`;
            setAsked({ ...plan, entity, name });
            return null;
          });
        }}
      >
        {label}
      </button>
    ),
    dialog: (entity: string) =>
      asked?.entity === entity && (
        <AskTwice
          id="forget"
          question={`This erases ${asked.name} from every copy, with no way back:`}
          lines={asked.lines}
          keep="Keep everything"
          go={`Forget ${asked.name} for good`}
          keepRef={keep}
          busy={busy}
          onKeep={close}
          onGo={() =>
            run(async () => {
              const done = await post<{ lines: string[] }>("/privacy/forget", { person: entity, token: asked.token });
              close();
              setGone(entity);
              return done.lines.join(" ");
            })
          }
        />
      ),
  };
}
