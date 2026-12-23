// Issue 156. Saves a sorted description through the routes World and Today already use:
// `/intake` (draft, confirm, observe) and `/recommend`. Only an entity has a draft form,
// so on "Save as drafts" an act for a card, a link to a new entity and a decision wait.
import { PERSON, type Item, type Sorted } from "./sort";

export type Post = <T>(path: string, body: unknown) => Promise<T>;
export type Done = { text: string; href: string };
export type Result = {
  done: Done[];
  /** What was not saved, ready to correct and save again. */
  left: Sorted;
  /** Why, by key. */
  why: Record<string, string>;
};

/** What a card says of the same situation. Then nothing is saved yet. */
type Held = { held?: { when: string; then: string }[] };

/** Where a card says your account came from. */
const SOURCE = "Your description in Today";
const UNSTATED = "Not stated";
/** The longest answer the server takes, in bytes. */
const LIMIT = 4096;

const line = (s: string) => s.replace(/\s+/g, " ").trim();
const bytes = (s: string) => new TextEncoder().encode(s).length;
/** The sentences that fit in one answer, from the first. */
function account(said: string[]): string {
  let all = "";
  for (const s of said.map(line)) {
    if (bytes(all + " " + s) > LIMIT) break;
    all = (all + " " + s).trim();
  }
  return all;
}
const card = (kind: string, entity: string) => `/world/${encodeURIComponent(kind.split("/").pop()!)}/${encodeURIComponent(entity)}`;

function interview(i: Item) {
  const said = i.said.length ? i.said : [i.name];
  const person = i.kind === PERSON;
  return {
    mode: person ? "person" : "thing",
    name: line(i.name),
    kind: i.kind,
    from: "",
    to: "",
    sentence: account([said[0]]) || line(i.name),
    answers: (person
      ? [account(said), i.acts[0]?.when ?? "", i.acts[0]?.did ?? "", i.handle, SOURCE]
      : [i.event || UNSTATED, i.dependency || UNSTATED, i.prediction, SOURCE]
    ).map(line),
  };
}

/** Whether there is anything to save at all. */
export const savable = (x: Sorted) => x.items.some((i) => !i.known || i.acts.length) || x.links.length + x.decisions.length > 0;

/** Whether "Save as drafts" has anything to save. */
export const draftable = (x: Sorted) =>
  x.items.some((i) => !i.known) || x.links.some((l) => [l.from, l.to].every((k) => x.items.find((i) => i.key === k)?.known));

export async function save(x: Sorted, confirm: boolean, post: Post): Promise<Result> {
  const done: Done[] = [];
  const why: Record<string, string> = {};
  const items: Item[] = [];
  const attempt = async (key: string, run: () => Promise<void>) => {
    try {
      await run();
      return true;
    } catch (e) {
      why[key] = e instanceof Error ? e.message : String(e);
      return false;
    }
  };
  const draft = async (input: object, replace?: string) => (await post<{ id: string }>("/intake", { action: "draft", input, replace })).id;

  for (const given of x.items) {
    const i = { ...given, acts: [...given.acts] };
    items.push(i);
    if (!i.known) {
      const saved = await attempt(i.key, async () => {
        i.draft = await draft(interview(i), i.draft);
        if (!confirm) return;
        i.known = (await post<{ entity: string }>("/intake", { action: "confirm", id: i.draft })).entity;
        i.draft = undefined;
        // The first act went in with the interview.
        i.acts = i.kind === PERSON ? i.acts.slice(1) : [];
      });
      if (!saved) continue;
      done.push(i.known ? { text: i.name, href: card(i.kind, i.known) } : { text: i.name + ", as a draft to review", href: "/world" });
    }
    if (!confirm) {
      if (i.known && i.acts.length) why[i.key] = "This goes on the card when you choose Confirm and save.";
      continue;
    }
    const entity = i.known!;
    while (i.acts.length) {
      const { when, did, told } = i.acts[0];
      const saved = await attempt(i.key, async () => {
        const { held } = await post<Held>("/intake", { action: "observe", entity, when: line(when), then: line(did), both: told });
        if (!held) return;
        i.acts[0] = { ...i.acts[0], told: true };
        const says = held.map((h) => `${h.when} → ${h.then}`).join("; ");
        throw new Error(`The card already says: ${says}. Save again to keep both, or replace it on the card.`);
      });
      if (!saved) break;
      i.acts.shift();
      done.push({ text: `${i.name}: ${line(did)}`, href: card(i.kind, entity) });
    }
  }

  const entity = (key: string) => (key.startsWith("#") ? items.find((i) => i.key === key)?.known : key);
  const name = (key: string) => items.find((i) => i.key === key)?.name ?? x.known.find((k) => k.id === key)?.name ?? key;
  const links = [];
  for (const l of x.links) {
    const [from, to] = [entity(l.from), entity(l.to)];
    if (!from || !to) {
      why[l.key] = `Waits until ${[l.from, l.to].filter((k) => !entity(k)).map(name).join(" and ")} is confirmed.`;
      links.push(l);
      continue;
    }
    const saved = await attempt(l.key, async () => {
      const id = await draft({ mode: "link", name: line(l.label), kind: "", from, to, sentence: line(`${name(l.from)} ${l.label} ${name(l.to)}`), answers: [l.direction, l.strength] });
      if (confirm) await post("/intake", { action: "confirm", id });
    });
    if (saved) done.push({ text: `${name(l.from)} → ${name(l.to)}` + (confirm ? "" : ", as a draft to review"), href: confirm ? "/world?focus=" + encodeURIComponent(from) : "/world" });
    else links.push(l);
  }

  // What you wrote you want to predict goes with the decision: its subject's, or else the
  // first in the description (issue 266).
  const predicted = (about: string) =>
    [items.find((i) => i.key === about || i.known === about), ...items].map((i) => i?.prediction.trim()).find(Boolean);
  const decisions = [];
  for (const d of x.decisions) {
    const about = entity(d.about);
    if (!confirm || !about) {
      why[d.key] = about ? "This is compared when you choose Confirm and save." : `Waits until ${name(d.about)} is confirmed.`;
      decisions.push(d);
      continue;
    }
    const saved = await attempt(d.key, async () => {
      const predict = predicted(d.about);
      const { described } = await post<{ described: string }>("/recommend", { wait_ms: 0, text: d.text.trim(), about, ...(predict && { predict }) });
      done.push({ text: "Compare choices about " + name(d.about), href: "/s/" + encodeURIComponent(described) });
    });
    if (!saved) decisions.push(d);
  }

  // Keep an item while it, or something that names it, is still to be saved.
  const needed = new Set([...links.flatMap((l) => [l.from, l.to]), ...decisions.map((d) => d.about), ...Object.keys(why)]);
  return { done, why, left: { ...x, items: items.filter((i) => needed.has(i.key)), links, decisions } };
}
