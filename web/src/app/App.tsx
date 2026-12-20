import { LiveToday } from "../screens/decision/Today";
import { LiveCompare } from "../screens/decision/Compare";
import { LiveRehearse, LiveRuns } from "../screens/decision/Conversation";
import { useEffect, type ReactNode } from "react";
import type { NavEntry, ScreenId, ShellView } from "../view";
import { isLive, served, useView, variant, type ViewState } from "../data/source";
import { TipProvider } from "../parts/Tip";
import { Link } from "./Link";
import { Commands } from "./Commands";
import { AgentKey, AgentPanel, agentServed, useAgentOpen } from "./Agent";
import { landing, match, useLocation, type Route } from "./router";
import { SettingsLinks } from "./common";
import { Today } from "../screens/Today";
import { Compare } from "../screens/Compare";
import { Runs } from "../screens/Runs";
import { Rehearse } from "../screens/Rehearse";
import { World } from "../screens/World";
import { SPOT } from "../screens/MapLevels";
import { FILTERS } from "../screens/links";
import { Entity } from "../screens/Entity";
import { Ledger } from "../screens/Ledger";
import { Sources } from "../screens/Sources";
import type { SettingLine } from "../view";

/** The eight screens, as the mock-up links them on its invented example. */
const DEFAULT_NAV: NavEntry[] = [
  { screen: "today", label: "Today", href: "/today" },
  { screen: "compare", label: "Compare", href: "/s/atlas-slip" },
  { screen: "runs", label: "Runs", href: "/s/atlas-slip/runs/0417" },
  { screen: "rehearse", label: "Rehearse", href: "/chat/maya" },
  { screen: "world", label: "World", href: "/world" },
  { screen: "entity", label: "Entity card", href: "/world/person/maya" },
  { screen: "ledger", label: "Ledger", href: "/ledger" },
  { screen: "sources", label: "Sources", href: "/sources" },
];

/**
 * Served live, until the server fills the sidebar: the screens it fills that open
 * without naming a situation, run or entity. No live link carries an example's name.
 */
export function liveNav(): NavEntry[] {
  return DEFAULT_NAV.filter((n) => served(n.screen) && match(n.href).key === undefined);
}

/** A screen's name, as the sidebar gives it. */
function nameOf(screen: ScreenId): string {
  return DEFAULT_NAV.find((n) => n.screen === screen)!.label;
}

/** "Ledger and Sources"; "Today, Ledger and Sources". */
function and(names: string[]): string {
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

const symbols: Record<ScreenId, string> = {
  today: "M12 2v3m0 14v3M2 12h3m14 0h3M5 5l2 2m10 10 2 2M5 19l2-2M17 7l2-2M7 12l5-5 5 5-5 5z",
  world: "M4 14l6-8m4 0 6 8M7 17h10M9 5a3 3 0 1 0 6 0 3 3 0 1 0-6 0M1 17a3 3 0 1 0 6 0 3 3 0 1 0-6 0M17 17a3 3 0 1 0 6 0 3 3 0 1 0-6 0",
  ledger: "M5 3h15v18H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2M8 3v18m4-12h4m-4 5h4",
  sources: "M3 15V5h7l2 3h9v12H3zM3 13h6l2 2h2l2-2h6",
  compare: "M4 12h5l7-7h5m-5 14h5l-5-5m5 5-1-5M9 12l7 7M17 2l4 3-4 4",
  runs: "M5 4l15 8-15 8z",
  rehearse: "M3 4h18v13H9l-6 4zM8 10h8",
  entity: "M12 2l9 6v9l-9 5-9-5V8zM3 8l9 5 9-5m-9 5v9",
};

function Side({ shell, current }: { shell: ViewState<ShellView>; current: ScreenId | "missing" }) {
  const nav = shell.status === "ready" ? shell.view.nav : isLive() ? liveNav() : DEFAULT_NAV;
  const shortcuts = isLive() && served("today") && served("world") && served("sources") && served("ledger");
  const agent = agentServed();
  const brand = <Link className="brand" href={landing()}>Rehearsal</Link>;
  const foot = shell.status === "ready" ? shell.view.foot : ["Local only"];
  return (
    <div className="side">
      {shortcuts ? <div className="brand-tools">{brand}<Commands /></div> : brand}
      <nav aria-label="Screens">
        <ul>
          {nav.map((n) => (
            <li key={n.screen}>
              <Link className="tab" href={n.href} aria-current={n.screen === current ? "page" : undefined}>
                <svg className="nav-symbol" viewBox="0 0 24 24" aria-hidden="true" width="17" height="17">
                  <path d={symbols[n.screen]} fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" strokeLinecap="round" />
                </svg>
                {n.label}
                {n.count !== undefined && (
                  <span className="ct">
                    <span className="sr-only">, </span>
                    {n.count}
                  </span>
                )}
              </Link>
            </li>
          ))}
        </ul>
      </nav>
      {agent && <AgentKey />}
      <div
        key={current}
        className="pixel-window"
        data-scene={current === "compare" || current === "rehearse" ? "write" : current === "ledger" || current === "runs" ? "reflect" : "read"}
        aria-hidden="true"
      />
      <div className="side-foot">
        {foot.map((f) => (
          <p key={f}>{f}</p>
        ))}
      </div>
    </div>
  );
}

/** The frame of every screen: marks when its view model has been read, and ends with its settings. */
export function Frame({ vs, title, settings, children }: { vs: ViewState<unknown>; title: string; settings?: SettingLine[]; children: ReactNode }) {
  useEffect(() => {
    document.title = `${title} · Rehearsal`;
  }, [title]);
  return (
    <main className="screen" data-ready={vs.status !== "loading"}>
      {children}
      {!!settings?.length && (
        <details className="note">
          <summary>Settings for {title}</summary>
          <SettingsLinks settings={settings} />
        </details>
      )}
    </main>
  );
}

/** The way back to a screen that works. */
function Home() {
  const home = landing();
  return <Link href={home}>Open {nameOf(match(home).screen as ScreenId)}</Link>;
}

function Missing() {
  return (
    <main className="screen" data-ready="true">
      <div className="head">
        <div>
          <h1 tabIndex={-1}>No such screen</h1>
          <p>
            Choose a screen from the navigation. <Home />.
          </p>
        </div>
      </div>
    </main>
  );
}

/** A screen the server does not fill yet: one explanation, and the way to one that works. */
function Unavailable({ screen }: { screen: ScreenId }) {
  const name = nameOf(screen);
  useEffect(() => {
    document.title = `${name} · Rehearsal`;
  }, [name]);
  const working = DEFAULT_NAV.filter((n) => served(n.screen)).map((n) => n.label);
  return (
    <main className="screen" data-ready="true" data-unavailable={screen}>
      <div className="head">
        <div>
          <h1 tabIndex={-1}>{name}</h1>
          <p>
            Not available yet: this version fills {and(working)} from your records. <Home />.
          </p>
        </div>
      </div>
    </main>
  );
}

function Screen({ route, which }: { route: Route; which: string }) {
  if (route.screen !== "missing" && !served(route.screen)) return <Unavailable screen={route.screen} />;
  switch (route.screen) {
    case "today":
      if (isLive()) return <LiveToday />;
      return <Today which={which} />;
    case "compare":
      if (isLive()) return <LiveCompare id={route.key!} />;
      return <Compare situation={route.key!} which={which} />;
    case "runs":
      if (isLive()) return <LiveRuns id={route.key!} seed={route.run!} />;
      return <Runs which={which} />;
    case "rehearse":
      if (isLive()) return <LiveRehearse person={route.key!} />;
      return <Rehearse which={which} />;
    case "world":
      return <World which={which} />;
    case "entity":
      return <Entity which={which} entity={route.key!} />;
    case "ledger":
      return <Ledger which={which} />;
    case "sources":
      return <Sources which={which} />;
    default:
      return <Missing />;
  }
}

export function App() {
  const loc = useLocation();
  const route = match(loc.pathname);
  const shell = useView<ShellView>("shell", undefined, "filled", undefined, served("shell"));
  const which = variant(loc.search);
  const agentOpen = useAgentOpen() && agentServed();
  // The map owns its selection and its filters. Other route changes still reset the screen.
  const params = new URLSearchParams(loc.search);
  if (route.screen === "world") for (const name of ["me", "guides", ...SPOT, ...FILTERS]) params.delete(name);
  return (
    <TipProvider>
      <div className="app" data-screen={route.screen} data-agent={agentOpen ? "open" : undefined}>
        <Side shell={shell} current={route.screen} />
        <Screen key={loc.pathname+"?"+params.toString()} route={route} which={which} />
        {agentServed() && <AgentPanel />}
      </div>
    </TipProvider>
  );
}
