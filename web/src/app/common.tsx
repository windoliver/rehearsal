import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Action, SettingLine } from "../view";
import { isLive, settingsHref } from "../data/source";
import { request } from "../screens/decision/shared";
import { Link } from "./Link";

/** A button, or a link styled as one when it opens another screen. */
export function Btn({ action, small }: { action: Action; small?: boolean }) {
  const cls = `btn${action.primary ? " btn-p" : ""}${small ? " btn-s" : ""}`;
  if (action.href) {
    return (
      <Link className={cls} href={action.href}>
        {action.label}
      </Link>
    );
  }
  return (
    <button className={cls} type="button">
      {action.label}
    </button>
  );
}

export function Buttons({ labels, small = true }: { labels: string[]; small?: boolean }) {
  return (
    <span className="actions">
      {labels.map((l) => (
        <Btn key={l} action={{ label: l }} small={small} />
      ))}
    </span>
  );
}

/** The screen's title, what it holds in a sentence, and its actions. */
export function Head({ title, summary, actions, lead }: { title: string; summary?: ReactNode; actions?: ReactNode; lead?: ReactNode }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    // After moving between screens, start reading at the new screen's title.
    if (document.activeElement && document.activeElement !== document.body && document.activeElement.closest(".side")) ref.current?.focus();
  }, [title]);
  const text = (
    <div>
      <h1 ref={ref} tabIndex={-1}>
        {title}
      </h1>
      {summary !== undefined && <p>{summary}</p>}
    </div>
  );
  return (
    <div className="head">
      {lead ? (
        <div className="who">
          {lead}
          {text}
        </div>
      ) : (
        text
      )}
      {actions && <div className="actions">{actions}</div>}
    </div>
  );
}

export function summaryOf(status: "loading" | "failed" | "ready", ready: () => ReactNode, error?: string): ReactNode {
  if (status === "loading") return "Loading…";
  if (status === "failed") return `Could not load this screen. ${error ?? ""}`.trim();
  return ready();
}

/** A value as the form takes it: a list by its commas, and words without quotes. */
const typed = (value: string) => value.replace(/["[\]]/g, "");

/** Change one of these settings here. The server checks the value, as `rehearsal set` does. */
function ChangeSetting({ settings }: { settings: SettingLine[] }) {
  const [key, pick] = useState(settings[0].key);
  const now = settings.find((s) => s.key === key) ?? settings[0];
  const [value, write] = useState<string>();
  const [said, say] = useState("");
  const [busy, mark] = useState(false);
  async function save() {
    mark(true);
    say("");
    try {
      await request("/settings", { method: "POST", body: JSON.stringify({ key: now.key, value }) });
      write(undefined);
      say("Saved.");
    } catch (e) {
      say(e instanceof Error ? e.message : "This could not be saved.");
    } finally {
      mark(false);
    }
  }
  return (
    <form
      className="actions"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <label>
        Change{" "}
        <select value={now.key} onChange={(e) => { pick(e.target.value); write(undefined); say(""); }}>
          {settings.map((s) => <option key={s.key}>{s.key}</option>)}
        </select>
      </label>
      <label>
        to <input value={value ?? typed(now.value)} onChange={(e) => { write(e.target.value); say(""); }} />
      </label>
      <button className="btn btn-s" disabled={busy || !value?.trim()}>Save</button>
      <span role="status">{said}</span>
    </form>
  );
}

/** The settings.toml lines that govern this screen. There is no settings screen. */
export function SettingsLinks({ settings }: { settings: SettingLine[] | undefined }) {
  if (!settings || settings.length === 0) return null;
  return (
    <footer className="settings-note" data-settings="">
      <span>Set in settings.toml:</span>
      {settings.map((s) => (
        <a key={s.key} href={settingsHref(s.line)} data-key={s.key}>
          <code>
            {s.key} = {s.value}
          </code>{" "}
          line {s.line}
        </a>
      ))}
      {settings.some((s) => s.key.startsWith("endpoints.")) && (
        <p>
          <code>local</code> keeps your records on this machine: Claude, other agents and the terminal get a count and a link. Any other
          word, such as <code>hosted</code>, lets them read your records.
        </p>
      )}
      {isLive() && <ChangeSetting settings={settings} />}
    </footer>
  );
}
