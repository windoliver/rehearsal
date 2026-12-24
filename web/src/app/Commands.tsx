import { useEffect, useRef, useState } from "react";
import { AgentRequest } from "../parts/AgentRequest";
import { toggleTheme } from "./theme";
import { navigate } from "./router";
import "../styles/commands.css";

// Commands navigate, prepare a draft or set a local preference. No shell dispatch,
// connector calls or private arguments in external agent URLs.
const commands = [
  ["agent", "Start with Claude Code or Codex", ""],
  ["today", "Check decisions and changes", "/today"],
  ["sources", "Choose a source or file", "/sources"],
  ["world", "Explore the knowledge map", "/world"],
  ["top", "See who and what matters most now", "/world?ask=top"],
  ["context", "Find a subject or enter its ID", "/world"],
  ["chat", "Practise privately with a person · /chat maya", "/world"],
  ["compare", "Describe a decision", "/today?describe"],
  ["methods", "Review a guide or rule", "/world?methods=1"],
  ["theme", "Switch between Ark night and daylight", ""],
  ["ledger", "Check past outcomes", "/ledger"],
  ["kind", "Define a type", "/world?add=kind"],
  ["entity", "Describe a project or thing", "/world?add=thing"],
  ["person", "Describe a person", "/world?add=person"],
  ["link", "Link two people or things", "/world?add=link"],
  ["hypothesis", "Draft a testable claim", "/world?add=hypothesis"],
] as const;

const aliases = new Map([["map","world"],["intake","sources"],["simulate","compare"],["rehearse","chat"],["rehearsal","agent"],["help",""]]);

export function Commands() {
  const launcher = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [query, change] = useState("/");
  const [agent, showAgent] = useState(false);
  function open() {
    change("/");
    showAgent(false);
    dialog.current?.showModal();
    input.current?.focus();
  }
  useEffect(() => {
    function shortcut(e: KeyboardEvent) {
      if (e.key !== "/" || e.altKey || e.metaKey || e.ctrlKey || e.isComposing || e.defaultPrevented || e.repeat) return;
      if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("textarea,input,select,[role=textbox]"))) return;
      if (document.querySelector('dialog[open], [role=alertdialog], [aria-modal=true]')) return;
      e.preventDefault();
      open();
    }
    document.addEventListener("keydown", shortcut);
    return () => document.removeEventListener("keydown", shortcut);
  }, []);
  const [raw, id, extra] = query.trim().replace(/^\//, "").split(/\s+/);
  const verb = aliases.get(raw.toLowerCase()) ?? raw.toLowerCase();
  const choices = commands.filter(([name]) => !extra && (id
    ? (name === "context" || name === "chat") && verb === name && /^[\w-]+$/.test(id)
    : name.startsWith(verb)));
  function select([name, , href]: typeof commands[number]) {
    if (name === "agent") {
      showAgent(true);
      requestAnimationFrame(() => dialog.current?.querySelector("textarea")?.focus());
      return;
    }
    dialog.current?.close();
    if (name === "theme") {
      toggleTheme();
      launcher.current?.focus({ preventScroll: true });
      return;
    }
    if (name === "chat" && id) return navigate("/chat/" + encodeURIComponent(id));
    navigate(name === "context" && id ? "/world?focus=" + encodeURIComponent(id) : href);
  }
  return (
    <>
      <button ref={launcher} type="button" className="command-key" aria-label="Commands" aria-keyshortcuts="/" aria-haspopup="dialog" title="Commands (/)" onClick={open}>/</button>
      <dialog ref={dialog} className="commands" aria-label="Commands" onClose={() => showAgent(false)}>
        <div className="command-heading">
          <b>{agent ? "Start with an agent" : "Commands"}</b>
          <button className="btn" type="button" onClick={() => dialog.current?.close()}>Close</button>
        </div>
        {agent ? <section className="agent-import"><AgentRequest task="intake" /></section> : <>
          <input ref={input} autoComplete="off" spellCheck={false} aria-label="Command" value={query}
            onChange={e => change(e.target.value)}
            onKeyDown={e => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Enter" && choices.length === 1) {
                // Don't let the same Enter click the control that regains focus.
                e.preventDefault();
                select(choices[0]);
              }
              if (e.key === "ArrowDown") {
                e.preventDefault();
                dialog.current?.querySelector<HTMLButtonElement>(".command-list button")?.focus();
              }
            }} />
          <div className="command-list" onKeyDown={e => {
            if (!(e.target instanceof HTMLButtonElement)) return;
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              const next = e.key === "ArrowDown" ? e.target.nextElementSibling : e.target.previousElementSibling;
              (next instanceof HTMLButtonElement ? next : input.current)?.focus();
            }
          }}>
            {choices.map(row => <button type="button" key={row[0]} onClick={() => select(row)}>
              <code>/{row[0]}</code><span>{row[0] === "chat" && id ? "Practise privately with " + id : row[1]}</span>
            </button>)}
            {choices.length === 0 && <p role="status">No matching command. Try /world or /context followed by an ID.</p>}
          </div>
        </>}
      </dialog>
    </>
  );
}
