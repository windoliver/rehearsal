import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Pick, date, fidelityReason, pretty, rationale } from "../src/screens/decision/shared";

test("rehearsal explains the reliability check in everyday language", () => {
  expect(fidelityReason("no model and prompt set are wired yet")).toMatch(/no model is connected/i);
  expect(fidelityReason("not tested yet under the set-up in effect: needs more history: 299 of 300 replies")).toContain("299 of 300 replies");
  expect(fidelityReason("failed the fidelity test under the set-up in effect (gain, gain_interval)")).toMatch(/unreliable|not reliable/i);
  expect(fidelityReason("passed the fidelity test under the set-up in effect")).toMatch(/passed.*check/i);
});

test("a finished comparison without a recommendation never says it is waiting for runs", () => {
  const message = (complete: boolean) => renderToStaticMarkup(<Pick choices={[]} complete={complete} />);
  expect(message(false)).toContain("Waiting for simulation results");
  expect(message(true)).toContain("No recommendation");
});

test("a missing track record and a close result give different explanations", () => {
  const explanation = (why: string) => renderToStaticMarkup(<Pick verdict={{ shown: "held_back", why }} choices={[]} />);
  expect(explanation("no scored record under this set-up yet")).toContain("no past results");
  expect(explanation("the choices' 80% intervals overlap")).toContain("too close to call");
  expect(explanation("still waiting for the last run")).toContain("still waiting for the last run");
});

test("a choice that asks one candidate reads as its choice, without the person's id", () => {
  expect(pretty("people/person_ask_them@tomas")).toBe("person ask them");
  expect(pretty("people/person_ask_them")).toBe("person ask them");
});

// #116. "Decide by Dec 13, 2:27 PM" was a deadline a year away.
test("a date in another year says its year, and one in this year does not", () => {
  const now = new Date();
  const next = new Date(now);
  next.setFullYear(now.getFullYear() + 1);
  expect(date(next.toISOString())).toContain(String(next.getFullYear()));
  expect(date(now.toISOString())).not.toContain(String(now.getFullYear()));
});

test("a listed move is an option, not an endorsement", () => {
  for (const trigger of ["advisor/described", "delivery/late"]) {
    const move = {
      choice: "wait",
      about: "Wait three hours",
      why: "a move the pack lists for " + trigger,
      role: "move",
      opens: [],
      not_forecast: [],
    };
    expect(rationale(move)).not.toMatch(/suggested|recommended/i);
  }
});
