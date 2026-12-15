import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Pick, date, fidelityReason, pretty, worded } from "../src/screens/decision/shared";

test("rehearsal explains the reliability check in everyday language", () => {
  expect(fidelityReason("no model and prompt set are wired yet")).toMatch(/no model is connected/i);
  expect(fidelityReason("not tested yet under the set-up in effect: needs more history: 299 of 300 replies")).toContain("299 of 300 replies");
  expect(fidelityReason("failed the fidelity test under the set-up in effect (gain, gain_interval)")).toMatch(/unreliable|not reliable/i);
  expect(fidelityReason("passed the fidelity test under the set-up in effect")).toMatch(/passed.*check/i);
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

// #202. An estimate keeps the name you gave it, even one shaped like an id.
test("a note puts words in place of ids and leaves an estimate's name alone", () => {
  const name = (id: string) => (id === "fx/go" ? "Go now" : pretty(id));
  expect(worded("if Speed (km/h) were 2 instead of 4, fx/go would lead", name, "Speed (km/h)")).toBe(
    "if Speed (km/h) were 2 instead of 4, Go now would lead",
  );
  expect(worded("untested: doubling the weight on fx/done-v1", name)).toBe("doubling the weight on done");
});

// #116. "Decide by Dec 13, 2:27 PM" was a deadline a year away.
test("a date in another year says its year, and one in this year does not", () => {
  const now = new Date();
  const next = new Date(now);
  next.setFullYear(now.getFullYear() + 1);
  expect(date(next.toISOString())).toContain(String(next.getFullYear()));
  expect(date(now.toISOString())).not.toContain(String(now.getFullYear()));
});
