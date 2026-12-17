// Sentence 4: one set of shared parts. Each part is tested once, on fixtures.
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Panel } from "../src/parts/Panel";
import { GroundingBadge, StateBadge, TierBadge } from "../src/parts/Badge";
import { IntervalBar } from "../src/parts/IntervalBar";
import { ShareBar } from "../src/parts/ShareBar";
import { CountedList } from "../src/parts/CountedList";
import { Table } from "../src/parts/Table";
import { Rich } from "../src/parts/Rich";
import { AgentRequest } from "../src/parts/AgentRequest";
import type { Corrections, Panel as PanelState, TodayView } from "../src/view";

const today: TodayView = JSON.parse(readFileSync(join(import.meta.dirname, "../public/fixtures/today/filled.json"), "utf8"));

function corrected(panel: PanelState<Corrections>) {
  return renderToStaticMarkup(
    <Panel id="today.corrected" title="Corrected this week" panel={panel} isEmpty={(d) => d.items.length === 0} empty="Nothing was corrected this week.">
      {(d) => <ul>{d.items.map((i, n) => <li key={n}><Rich value={i.title} /></li>)}</ul>}
    </Panel>,
  );
}

describe("Panel: four states", () => {
  it("filled renders the data", () => {
    const html = corrected(today.panels.corrected);
    expect(html).toContain('data-state="filled"');
    expect(html).toContain("Tomás replies less than assumed");
  });
  it("empty says so in words", () => {
    const html = corrected({ status: "ready", data: { items: [] } });
    expect(html).toContain('data-state="empty"');
    expect(html).toContain("Nothing was corrected this week.");
  });
  it("loading is marked busy and says so", () => {
    const html = corrected({ status: "loading" });
    expect(html).toContain('data-state="loading"');
    expect(html).toContain('aria-busy="true"');
    expect(html).toContain("Loading");
  });
  it("failed names the error", () => {
    const html = corrected({ status: "failed", error: "The ledger could not be read." });
    expect(html).toContain('data-state="failed"');
    expect(html).toContain("Could not load");
    expect(html).toContain("The ledger could not be read.");
  });
  it("partial and stale data say so in words", () => {
    const ready = today.panels.corrected;
    if (ready.status !== "ready") throw new Error("fixture");
    expect(corrected({ ...ready, caveat: { kind: "partial", text: "84 of 120 runs." } })).toMatch(/Partial[^<]*<\/b>\s*84 of 120 runs\./);
    expect(corrected({ ...ready, caveat: { kind: "stale", text: "Calendar is 2 days behind." } })).toMatch(/Stale[^<]*<\/b>\s*Calendar is 2 days behind\./);
  });
});

describe("Badge", () => {
  it("grounding badges carry their word, not only a style", () => {
    for (const g of ["observed", "rule", "fitted", "voice", "assumed"] as const) {
      expect(renderToStaticMarkup(<GroundingBadge grounding={g} />)).toContain(`>${g}<`);
    }
  });
  it("tier badges carry the tier number and its name", () => {
    expect(renderToStaticMarkup(<TierBadge tier={3} name="Scored here" />)).toMatch(/Tier 3 · Scored here/);
  });
  it("state badges carry their text beside the tone", () => {
    const html = renderToStaticMarkup(<StateBadge badge={{ text: "Needs sign-in", tone: "crit" }} />);
    expect(html).toContain("Needs sign-in");
    expect(html).toContain("crit");
  });
});

describe("IntervalBar", () => {
  it("places the interval and states it in words", () => {
    const html = renderToStaticMarkup(<IntervalBar lo={52} hi={74} estimate={64} series={1} label="A · Tell Maya today. Cut approved" />);
    expect(html).toContain("--lo:52");
    expect(html).toContain("--hi:74");
    expect(html).toContain("--m:64");
    expect(html).toContain("A · Tell Maya today. Cut approved: 64%. 80% interval: 52 to 74%");
  });
});

describe("ShareBar", () => {
  it("draws the share and prints it", () => {
    const html = renderToStaticMarkup(<ShareBar label="Asks for the plan in writing" share={45} />);
    expect(html).toContain("--v:45");
    expect(html).toContain("45%");
    expect(html).toContain("Asks for the plan in writing");
  });
});

describe("CountedList", () => {
  it("shows its name and count in the summary", () => {
    const html = renderToStaticMarkup(<CountedList name="Held back" count={2} note="kept 14 days" open><li>x</li></CountedList>);
    expect(html).toMatch(/<summary[^>]*>.*Held back.*>2<.*kept 14 days.*<\/summary>/);
    expect(html).toContain("<details");
    expect(html).toContain(" open");
  });
});

describe("Table", () => {
  it("scrolls inside its panel, not the page", () => {
    const html = renderToStaticMarkup(<Table head={["Forecast", "Said"]}><tr><td>a</td><td>b</td></tr></Table>);
    expect(html).toMatch(/^<div class="tbl-scroll"[^>]*><table/);
    expect(html).toContain("<th>Forecast</th>");
  });
});

describe("Rich", () => {
  it("marks quoted evidence apart from the words around it", () => {
    const html = renderToStaticMarkup(<Rich value={today.panels.situations.status === "ready" ? today.panels.situations.data.items[0].why : []} />);
    expect(html).toContain('<q class="ev">need a real date before Thursday</q>');
  });
});

describe("AgentRequest", () => {
  const request = (task: Parameters<typeof AgentRequest>[0]["task"]) =>
    renderToStaticMarkup(<AgentRequest task={task} />).match(/<textarea[^>]*>([^<]*)<\/textarea>/)?.[1] ?? "";
  // Issue 301, point 8: the requests to check a conversation, a measurement or evidence
  // read the decision's list first, and still hold no record text, name or path.
  it("asks to read what the decision is missing first, with no record in the words", () => {
    for (const task of ["conversation", "measurement", "evidence"] as const) {
      const text = request(task);
      expect(text.match(/Read what the decision is missing first\./g), task).toHaveLength(1);
      expect(text, task).not.toMatch(/\/|@|token|Maya|Dan|Tom[aá]s|Cedar/);
    }
    for (const task of ["demo", "method", "intake", "monitor", "import"] as const) {
      expect(request(task), task).not.toContain("is missing first");
    }
  });
});
