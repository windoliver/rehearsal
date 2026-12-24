// Issue 156. One description in your own words, sorted into what World and Compare take:
// people and what they did, projects and organizations, links, and decisions.
//
// Rules only, run in the browser, so no text leaves the computer and no model is called.
// A rule that is not sure leaves a blank, and each blank becomes a question for you. The
// text is data: nothing in it is followed as an instruction.
//
// After a prototype by christincha (windoliver/rehearsal#156).

export type Known = { id: string; name: string; kind: string };
/** One thing a person did, and the situation they did it in. */
export type Act = {
  when: string;
  did: string;
  /** You were told what the card says of this situation already. */
  told?: boolean;
};
export type Item = {
  key: string;
  /** The name as the text writes it, longest first. */
  aliases: string[];
  name: string;
  /** Empty until it is clear what the name is. */
  kind: string;
  /** The entity in World it is. */
  known?: string;
  /** Entities in World it could be. */
  maybe: Known[];
  /** The draft saved for it, until it is confirmed. */
  draft?: string;
  /** The sentences about it, word for word. */
  said: string[];
  acts: Act[];
  handle: string;
  event: string;
  dependency: string;
  prediction: string;
};
export type Tie = { key: string; from: string; to: string; label: string; direction: string; strength: string };
/** `about` is an item's key, or the id of an entity in World. */
export type Decision = { key: string; text: string; about: string };
export type Sorted = {
  items: Item[];
  links: Tie[];
  decisions: Decision[];
  /** Entities in World a decision can be about, whether or not the text names them. */
  known: Known[];
  /** Sentences nothing was read from. */
  rest: string[];
};

export const PERSON = "people/person";
export const KINDS: [string, string][] = [
  [PERSON, "A person"],
  ["work/project", "A project"],
  ["yours/organization", "An organization"],
  ["people/team", "A team"],
];

const words = (list: string) => new Set(list.split(/\s+/));
/** Capitalized words that open a sentence, or name a day, a month or a tool. */
const NOT_NAMES = words(
  "I We You He She They It The A An This That These Those There Here My Our Your Their His Her Its Not No Yes Ok OK Hi Hello Hey Dear Thanks " +
    "Mr Mrs Ms Dr Prof And But So Or If Then Also Maybe Perhaps Because However Still Just Only Even Once Again Now Later Earlier Finally Today Tomorrow Yesterday Tonight " +
    "When While After Before During Until Since At In On By For From To With Without About As Over What Who Whom Which Where Why How Whether Unsure " +
    "Should Could Would Can Will Shall Might May Must Do Did Does Is Are Was Were Has Have Had Be Been Let " +
    "Met Told Asked Ask Tell Called Call Emailed Email Texted Text Messaged Message Pinged Ping Saw See Got Sent Send Gave Heard Spoke Talked Chatted Wrote Paid Joined Visited Thanked Reminded Remind Helped Help " +
    "Reviewed Review Discussed Finished Started Worked Working Went Made Took Interviewed Check Follow Wait Waiting Spent Long Short Quick Good Great Bad Big Small New Old First Second Third Last Next Another Some Any All Both Each Every Most Many Several " +
    "Meeting Lunch Dinner Breakfast Coffee Drinks Standup Sync Chat Work Traffic Everyone Everybody Everything Nobody Nothing Someone Somebody Something People Deadline Budget Draft Launch Project Team Company Client Customer Vendor Supplier Boss Manager Sales Marketing Finance Legal Engineering Design Support " +
    "Monday Tuesday Wednesday Thursday Friday Saturday Sunday January February March April June July August September October November December Christmas Easter Thanksgiving " +
    "Slack Zoom Teams Gmail Outlook Google WhatsApp GitHub Jira Notion Excel PowerPoint English French German Spanish Chinese",
);

/** Names that are also words, so somebody in World called Will is not in "I will". */
const ALSO_WORDS = words("will mark may grace hope rose art bill sue pat rob drew dawn joy faith frank jack june april august summer max chance");

/** A verb only a person is the subject of. */
const SAYS =
  "said|says|told|asked|asks|agreed|promised|offered|replied|answered|wrote|emailed|called|texted|messaged|suggested|mentioned|thinks|thought|wants|wanted|hopes|hoped|reminded|warned|complained|apologi[sz]ed|forgot|volunteered|explained|reviewed|refused|declined|responded|" +
  "(?:has|have|had|did)(?:n['’]t|\\s+not)\\s+(?:replied|reply|responded|respond|answered|answer|agreed|agree|said|say)";
/** A verb for something done, which a later record can confirm or contradict. */
const DID =
  `(?:${SAYS}|sent|gave|took|brought|left|came|went|made|got|found|did|paid|met|spoke|kept|chose|` +
  "(?:has|have|had|did|does)(?:n['’]t|\\s+not)\\s+\\p{Ll}+|(?:has|have|had)\\s+(?:just\\s+|already\\s+)?\\p{Ll}+(?:ed|en)|\\p{Ll}+ed)";
const ADVERB = "(?:(?:still|also|already|just|then|never|finally|later|again|even|\\p{Ll}+ly)\\s+)*";
/** "Lena from Cedar said": the name after "from" says where, not who. */
const FROM = "(?:\\s+(?:from|at|of|in)\\s+(?:the\\s+)?\\p{Lu}[\\p{L}'’-]*(?:\\s\\p{Lu}[\\p{L}'’-]*)*)?";
const ROLE = /\b(?:my|our|the|her|his|their)\s+(?:\w+\s+)?(?:manager|boss|lead|director|colleague|coworker|teammate|friend|partner|wife|husband|brother|sister|mother|father|son|daughter|mentor|landlord|lawyer|doctor|designer|engineer|assistant|neighbou?r)\s*$/i;
const MODAL = "(?:will|might|may|could|would|should|is\\s+going\\s+to|has\\s+to|needs\\s+to)";
const PROJECT = "project|launch|release|rollout|migration|product|app|report|proposal|plan|campaign|milestone|roadmap|demo|event";
const TEAM = "team|group|squad";
const ORGANIZATION = "company|client|customer|vendor|supplier|agency|bank|firm|school|university|hospital";
const THING = `${PROJECT}|${TEAM}|${ORGANIZATION}`;
const thing = (word: string) =>
  new RegExp(`^(?:${PROJECT})$`).test(word) ? "work/project" : new RegExp(`^(?:${TEAM})$`).test(word) ? "people/team" : "yours/organization";

/** Verbs that tie two names, with the way one pushes the other when the verb says it. */
const TIES: [RegExp, string][] = [
  [/supports|helps|funds|sponsors|supplies/, "up"],
  [/blocks|is blocking|delays|is delaying/, "down"],
  [/leads|led|owns|runs|manages|works on|is working on/, ""],
];

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");
/** `name` as a whole word: "Dan" is not in "Danube", and is in "让Dan先看". */
const WORD = "[\\p{Script=Latin}\\p{N}]";
const whole = (names: string[], flags = "u") => new RegExp(`(?<!${WORD}|${WORD}-)(?:${names.map(escape).join("|")})(?!${WORD}|-${WORD})`, flags);

function sentences(text: string): string[] {
  return text
    .split(/\n+|(?<=[.!?])(?<!\b(?:Mr|Mrs|Ms|Dr|Prof|vs|e\.g|i\.e)\.)["”’)]?\s+|(?<=[。！？])|;\s+/u)
    .map((s) => s.trim().replace(/^[-*•–—]\s+/, ""))
    .filter((s) => /\p{L}/u.test(s));
}

/** A sentence cut where a new subject starts: "I met Maya, | she promised …". */
const NEXT_SUBJECT = `(?:(?:I|we|she|he|they)\\b|\\p{Lu}[\\p{L}'’-]*(?:\\s\\p{Lu}[\\p{L}'’-]*)?(?:\\s+and\\s+\\p{Lu}[\\p{L}'’-]*)?${FROM}\\s+${ADVERB}${DID}(?!\\p{L})|(?:not sure|unsure|should)\\b)`;
const CUT = new RegExp(`(?:,\\s*(?:(?:and|but|so|then|because|while)\\s+)?|\\s+(?:and|but|so|because|while)\\s+|\\s+[–—-]\\s+)(?=${NEXT_SUBJECT})`, "u");
const clauses = (sentence: string) => sentence.split(CUT).map((c) => c.trim()).filter(Boolean);

const trimEnd = (s: string) => s.replace(/[\s.,!?;:。！？"”]+$/u, "").trim();
const CONNECTIVE = /^(?:(?:and|but|so|then|because|also|however|well)[,\s]+)+/i;
/** A situation as a card keeps it: "this morning" would go stale there. */
const situation = (s: string) =>
  trimEnd(
    trimEnd(s)
      .replace(CONNECTIVE, "")
      .replace(/^(?:today|yesterday|earlier|later|this (?:morning|afternoon|evening))[,\s]+(?=\S)/i, "")
      .replace(/[,\s]+(?:today|yesterday|earlier|last night|this (?:morning|afternoon|evening))$/i, ""),
  );

const TO_DECIDE =
  /\b(?:should|shall|do) (?:I|we)\b|(?:^|\b(?:I|I['’]m|we|we['’]re)\b[^,.;]*?|^\w+ )(?:(?:not sure|unsure|wondering|don['’]t know|torn|debating)\s+(?:if|whether|what|who|when|how|which|about|between|to)\b|(?:can['’]t decide|undecided|need to decide|have to decide|deciding)\b)/i;
/** A question about what happened is not one about what to do. */
const ASKS_A_FACT = /^(?:did|does|is|are|was|were|has|have|had|why)\b/i;

// The server refuses these on a card (crates/memory/src/checkable.rs). They are repeated
// here so the pop-up can ask for other words before anything is saved; a test compares
// the lists with the Rust file.
export const EVERY = [
  "always", "any time", "anytime", "at any time", "all the time", "every time", "in general", "generally",
  "usually", "whenever", "anything", "everything", "any situation", "in any situation",
];
export const TRAITS = ["is", "are", "was", "be", "being", "seems", "feels"];
export const HEDGES = ["sometimes", "may", "might", "could", "can", "possibly", "perhaps", "maybe", "occasionally"];
const plain = (s: string): string[] => s.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];

function unclear(field: "when" | "did", value: string): string | undefined {
  const said = plain(value);
  if (!said.length) return undefined;
  if (field === "when") return EVERY.includes(said.join(" ")) ? "Name one moment. A card cannot check “" + value.trim() + "”." : undefined;
  if (TRAITS.includes(said[0])) return "Say what they did. A card does not keep what someone is like.";
  const hedge = said.find((w) => HEDGES.includes(w));
  return hedge && `A later record cannot check “${hedge}”. Say it without the word, or leave it out.`;
}

type Found = { name: string; start: number; end: number; opens: boolean };
/** Runs of capitalized words that may name somebody or something. */
function names(sentence: string): Found[] {
  const found: Found[] = [];
  for (const m of sentence.matchAll(/(?<![\p{Script=Latin}\p{N}@._/-])\p{Lu}[\p{L}\p{N}]*(?:['’-]\p{Lu}\p{L}*)*/gu)) {
    const word = m[0];
    const start = m.index;
    const end = start + word.length;
    const rest = sentence.slice(end);
    // "Don't" is no Don, and an address names nobody by itself.
    if (NOT_NAMES.has(word) || /^(?:['’](?:t|re|ve|ll|d|m)\b|@)/.test(rest)) continue;
    // Capitals alone are an abbreviation, unless a word says what they name: "the HR team".
    if (!/\p{Ll}/u.test(word) && !new RegExp(`^\\s+(?:${THING})\\b`).test(rest)) continue;
    const last = found.at(-1);
    if (last && sentence.slice(last.end, start) === " ") {
      last.name += " " + word;
      last.end = end;
    } else found.push({ name: word, start, end, opens: !/\p{L}/u.test(sentence.slice(0, start)) });
  }
  return found;
}

/** What the words beside a name say it is. A word such as "project" says it outright. */
function evidence(sentence: string, at: Found, people: Set<string>): { kind: string; sure: boolean } | undefined {
  const before = sentence.slice(0, at.start);
  const after = sentence.slice(at.end);
  const noun = after.match(new RegExp(`^\\s+(${THING})\\b`))?.[1] ?? before.match(new RegExp(`\\b(${THING})\\s+$`, "i"))?.[1].toLowerCase();
  if (noun) return { kind: thing(noun), sure: true };
  if (/\b(?:Ltd|Inc|LLC|GmbH|Corp|Labs)$/.test(at.name) || /\bwork(?:s|ed|ing)?\s+(?:at|for)\s+$/i.test(before)) return { kind: "yours/organization", sure: true };
  if (/\bwork(?:s|ed|ing)?\s+on\s+$/i.test(before)) return { kind: "work/project", sure: true };
  const place = /\b(?:from|at|of|in)\s+(?:the\s+)?$/i.test(before);
  if (
    (!place && new RegExp(`^${FROM}\\s+${ADVERB}(?:${SAYS})(?!\\p{L})`, "u").test(after)) ||
    ROLE.test(before) ||
    /\b(?:Mr|Mrs|Ms|Dr|Prof)\.?\s+$/.test(before) ||
    /\b(?:email|message|note|call|text|reply|word)\s+from\s+$/i.test(before) ||
    /\b(?:met|saw|told|asked?|tell|call(?:ed)?|email(?:ed)?|text(?:ed)?|messaged?|thank(?:ed)?|remind(?:ed)?|ping(?:ed)?|invited?)\s+(?:up\s+)?(?:with\s+)?$/i.test(before) ||
    /\b(?:meet|met|meeting|coffee|lunch|dinner|breakfast|drinks|call|chat|chatted|spoke|speak|talk|talked|talking|sync|synced|catch-up|caught up|walk|walked|conversation|interview|follow(?:ed)? up)\s+(?:\p{L}+\s+){0,3}?(?:with|to)\s+$/iu.test(before) ||
    /\b(?:reply|replied|write|wrote|hear|heard|apologi[sz]e)\s+(?:back\s+)?(?:to|from)\s+$/i.test(before)
  )
    return { kind: PERSON, sure: false };
  // "with Maya and Dan", "Maya and Dan agreed": one is a person, so is the other.
  const beside = before.match(/([\p{Lu}][\p{L}'’ -]*?)(?:,\s*(?:and\s+)?|\s+and\s+)$/u)?.[1];
  return beside && [...people].some((p) => beside.endsWith(p)) ? { kind: PERSON, sure: false } : undefined;
}

/** What one name in a text was found to be. */
type Name = { aliases: string[]; kind: string; known?: Known; maybe: Known[]; at: number };

function collect(lines: string[], known: Known[]): Name[] {
  const all: Name[] = [];
  const inWorld = known.filter((k) => k.name.trim().length > 1);
  // Longest first, so "Atlas Weekly" is not read as "Atlas".
  const masked = [...lines];
  for (const k of [...inWorld].sort((a, b) => b.name.length - a.name.length)) {
    const written = whole([k.name], ALSO_WORDS.has(k.name.toLowerCase()) ? "gu" : "giu");
    const aliases = new Set<string>();
    let at = -1;
    masked.forEach((s, i) => {
      masked[i] = s.replace(written, (m, offset: number) => {
        if (at < 0) at = i * 1e4 + offset;
        aliases.add(m);
        return "\u0000".repeat(m.length);
      });
    });
    if (at < 0) continue;
    const same = inWorld.filter((o) => o.name === k.name);
    all.push({ aliases: [...aliases], at, ...(same.length > 1 ? { kind: "", maybe: same } : { kind: k.kind, known: k, maybe: [] }) });
  }
  const runs = masked.map(names);
  const elsewhere = new Set(runs.flat().filter((r) => !r.opens).map((r) => r.name));
  const people = new Set(all.filter((n) => n.kind === PERSON).flatMap((n) => n.aliases));
  const found = new Map<string, { kind: string; sure: boolean; at: number }>();
  // Twice, so a person found late still explains a name beside theirs.
  for (let pass = 0; pass < 2; pass++)
    runs.forEach((list, i) => {
      for (const run of list) {
        const after = masked[i].slice(run.end);
        if (run.opens && !run.name.includes(" ") && !elsewhere.has(run.name) && !new RegExp(`^(?:['’]s\\b|\\s+(?:${ADVERB}(?:${DID}|${MODAL}|is|was|has|${TIES.map(([v]) => v.source).join("|")})(?!\\p{L})|(?:${THING})\\b)|(?:,|\\s+and)\\s+\\p{Lu})`, "u").test(after)) continue;
        // "in Berlin", "via Signal": a place or a tool, not somebody to add.
        if (/\b(?:in|via)\s+$/i.test(masked[i].slice(0, run.start)) && !evidence(masked[i], run, people) && !found.has(run.name)) continue;
        const says = evidence(lines[i], run, people);
        const prior = found.get(run.name);
        if (!prior) found.set(run.name, { kind: says?.kind ?? "", sure: !!says?.sure, at: i * 1e4 + run.start });
        else if (says && !prior.sure && (says.sure || !prior.kind)) Object.assign(prior, says);
        if (found.get(run.name)!.kind === PERSON) people.add(run.name);
      }
    });
  for (const [name, f] of found) {
    // "Maya Chen", then "Maya": one person, unless two names start that way.
    const longer = [...found.keys()].filter((o) => o !== name && o.startsWith(name + " "));
    if (longer.length === 1) continue;
    const short = [...found.keys()].filter((o) => o !== name && !o.includes(" ") && name.startsWith(o + " ") && [...found.keys()].filter((p) => p.startsWith(o + " ")).length === 1);
    const kinds = [f, ...short.map((s) => found.get(s)!)];
    all.push({
      aliases: [name, ...short],
      kind: (kinds.find((k) => k.sure) ?? kinds.find((k) => k.kind) ?? f).kind,
      maybe: inWorld.filter((k) => k.name !== name && (k.name.startsWith(name + " ") || name.startsWith(k.name + " "))),
      at: Math.min(...kinds.map((k) => k.at)),
    });
  }
  // A name somebody in World may share is asked about, whatever the words beside it say.
  return all.map((n) => (n.maybe.length ? { ...n, kind: "" } : n)).sort((a, b) => a.at - b.at);
}

/**
 * Sort a description. `prefer` is the entity a decision is about when its words name
 * nobody: the subject of the example you started from.
 */
export function sort(text: string, known: Known[] = [], prefer = ""): Sorted {
  const lines = sentences(text);
  const found = collect(lines, known);
  // Somebody in World comes first: what the rest of the text says hangs off them.
  const items: Item[] = [...found.filter((n) => n.known), ...found.filter((n) => !n.known)].map((n, i) => ({
    key: "#" + i,
    aliases: n.aliases,
    name: n.known?.name ?? n.aliases[0],
    kind: n.kind,
    known: n.known?.id,
    maybe: n.maybe,
    said: [],
    acts: [],
    handle: "",
    event: "",
    dependency: "",
    prediction: "",
  }));
  const links: Tie[] = [];
  const decisions: Decision[] = [];
  const rest: string[] = [];
  const person = (i: Item) => i.kind === PERSON || !i.kind;
  const named = (s: string) =>
    items
      .map((item) => ({ item, at: s.search(whole(item.aliases)) }))
      .filter((n) => n.at >= 0)
      .sort((a, b) => a.at - b.at)
      .map((n) => n.item);

  /** Whom "she" means: the one person last spoken of, or nobody when there were two. */
  let focus: Item | undefined;
  let before: { text: string; about: Item[]; acted: boolean } | undefined;
  for (const line of lines) {
    const parts = clauses(line);
    const asks = /[?？]["”’)]?$/.test(line);
    const about = new Set<Item>();
    let used = false;
    let opening: { text: string; about: Item[]; acted: boolean } | undefined;
    let joint: Item[] = [];
    let lineActed = false;
    for (const clause of parts) {
      const here = named(clause);
      const at = clause.search(/\b(?:she|he|her|him|they|them)\b/i);
      const pronoun = at >= 0 ? focus : undefined;
      here.forEach((i) => about.add(i));
      if (pronoun) about.add(pronoun);

      const decide = TO_DECIDE.test(clause) || (asks && !ASKS_A_FACT.test(line) && parts.length === 1);
      let actors: Item[] = [];
      if (decide) {
        decisions.push({
          key: "d" + decisions.length,
          text: trimEnd(clause.replace(CONNECTIVE, "")) + (asks ? "?" : ""),
          // "Ask her about Juniper" is about her.
          about: (pronoun && !(here[0] && clause.search(whole(here[0].aliases)) < at) ? pronoun : here[0])?.key ?? "",
        });
        used = true;
      } else if (!asks) {
        const act = subject(clause, items, focus);
        if (act) {
          const trailing = act.did.match(/^(.+?)\s+((?:when|during|while)\s.+)$/);
          const spoken = (c?: typeof opening) => (c && !c.acted && act.who.some((w) => c.about.includes(w)) ? c.text : "");
          const led = opening && /^(?:when|after|during|before|while|at)\b/i.test(opening.text) ? opening.text : "";
          const when = situation(act.when || trailing?.[2] || led || spoken(opening) || (opening ? "" : spoken(before)));
          for (const who of new Set([...joint, ...act.who])) {
            who.acts.push({ when, did: trimEnd(trailing && !act.when ? trailing[1] : act.did) });
            about.add(who);
            // "Had lunch with Robin. He said …": only a person is a he.
            if (!who.kind && !who.maybe.length && act.pronoun) who.kind = PERSON;
          }
          actors = act.who;
          used = lineActed = true;
        }
      }
      for (const item of here) if (!item.known && item.kind !== PERSON) foresee(item, clause);
      if (!asks && !decide) {
        const found = ties(clause, named, focus);
        used ||= found.length > 0;
        for (const t of found) links.push({ key: "l" + links.length, strength: "", ...t });
      }

      // Names alone before a joint verb: "Maya | Priya agreed".
      const alone = !clause.replace(whole(here.flatMap((i) => i.aliases).concat("\u0000"), "gu"), "").replace(/\band\b|[,\s]/g, "");
      joint = alone ? here.filter(person) : [];
      const people = here.filter(person);
      const sure = people.filter((i) => i.kind === PERSON);
      // A name that may be a place does not take "he" from somebody who is surely a person.
      if (sure.length) focus = sure.length === 1 ? sure[0] : undefined;
      else if (people.length && (people.some((p) => actors.includes(p)) || focus?.kind !== PERSON)) focus = people.length === 1 ? people[0] : undefined;
      if (!alone) opening = { text: clause, about: [...here, ...(pronoun ? [pronoun] : [])], acted: !!actors.length || decide };
    }
    for (const item of about) item.said.push(line);
    const introduces = [...about].some((i) => !i.known);
    if (!used && !introduces) rest.push(line);
    before = { text: line, about: [...about], acted: lineActed || decisions.some((d) => line.includes(trimEnd(d.text))) };
  }

  for (const address of text.match(/[\w.+-]+@[\w-]+(?:\.[\w-]+)+/g) ?? []) {
    const owner = items.find((i) => address.toLowerCase().startsWith(i.aliases[0].split(" ")[0].toLowerCase()));
    if (owner) owner.handle ||= address;
  }
  // Nothing to add to World: then the description is the thing to decide, as you wrote it.
  if (!decisions.length && !links.length && items.every((i) => i.known && !i.acts.length) && (items.length || known.length) && lines.length)
    decisions.push({ key: "d0", text: text.trim(), about: items[0]?.key ?? "" });
  const only = items.length === 1 ? items[0].key : !items.length && known.length === 1 ? known[0].id : "";
  for (const d of decisions) d.about ||= prefer || only;
  return { items, links, decisions, known, rest: decisions.some((d) => d.text === text.trim()) ? [] : rest };
}

/** The item by any of its names, and the word for it: "the Atlas launch". */
const called = (i: Item) => `(?:${i.aliases.map(escape).join("|")})(?:\\s+(?:${THING}))?`;

/** What a clause says can happen to a project, and what it waits for. */
function foresee(item: Item, clause: string) {
  const next = clause.match(new RegExp(`${called(item)}\\s+${ADVERB}${MODAL}\\s+(?:not\\s+)?${ADVERB}(.+?)(?=[,.;!?]|\\s(?:and|but|so|because)\\s|$)`, "u"));
  if (next && !item.event) {
    item.event = next[1].trim();
    item.prediction = `Will ${item.name} ${item.event}?`;
  }
  const waits = clause.match(new RegExp(`${called(item)}\\s+(?:depends on|is waiting (?:for|on)|is blocked by|waits (?:for|on))\\s+(.+)$`, "u"));
  if (waits) item.dependency ||= trimEnd(waits[1]);
}

/** Links a clause states: "Maya leads the Atlas project". Two names together are no link. */
function ties(clause: string, named: (s: string) => Item[], focus?: Item): Omit<Tie, "key" | "strength">[] {
  return TIES.flatMap(([verb, direction]) => {
    const said = clause.match(new RegExp(`\\s(${verb.source})\\s`));
    if (!said) return [];
    const head = clause.slice(0, said.index! + 1);
    const tail = clause.slice(said.index! + said[0].length);
    const pronoun = new RegExp(`(?:^|\\s)(?:[Ss]he|[Hh]e)\\s+${ADVERB}$`, "u").test(head) ? focus : undefined;
    const from = named(head).find((i) => new RegExp(`${called(i)}\\s+${ADVERB}$`, "u").test(head)) ?? pronoun;
    const to = named(tail).find((i) => tail.search(whole(i.aliases)) <= 24);
    return from && to && from !== to ? [{ from: from.key, to: to.key, label: said[1], direction }] : [];
  });
}

/** Who a clause says did something, what, and the situation it opens with. */
function subject(clause: string, items: Item[], focus?: Item): { who: Item[]; did: string; when: string; pronoun: boolean } | undefined {
  const candidates = items.map((item) => ({ item, pronoun: false, m: clause.match(whole(item.aliases)) }));
  if (focus) candidates.push({ item: focus, pronoun: true, m: clause.match(/(?<![\p{L}'’])(?:[Ss]he|[Hh]e|[Tt]hey)(?![\p{L}'’])/u) });
  for (const { item, pronoun, m } of candidates.filter((c) => c.m).sort((a, b) => a.m!.index! - b.m!.index!)) {
    if (item.kind && item.kind !== PERSON) continue;
    const did = clause.slice(m!.index! + m![0].length).match(new RegExp(`^${FROM}\\s+(${ADVERB}${DID}(?!\\p{L}).*)$`, "su"))?.[1];
    const opening = clause.slice(0, m!.index!);
    if (!did || /\b(?:from|at|of|in)\s+(?:the\s+)?$/i.test(opening)) continue;
    const lead = opening.replace(ROLE, "").replace(CONNECTIVE, "").replace(/[,\s]+$/, "");
    const when = lead.match(/\b(?:when|after|during|before|while|at)\b.+$/i)?.[0] ?? "";
    // "If Dan agreed" did not happen, and "the deck Maya sent" is about a deck.
    if (/\b(?:if|unless|whether|until)\b/i.test(lead) || lead.split(/\s+/).length > 10) return undefined;
    if (!when && (/^(?:the|an?|my|our|his|her|their|what|which)\b/i.test(lead) || new RegExp(`(?<!\\p{L})${DID}(?!\\p{L})`, "u").test(lead.replace(/\bheard|noticed\b/g, "")))) return undefined;
    return { who: [item], did, when, pronoun };
  }
  return undefined;
}

/** One thing to fill in. The pop-up shows those still open; the review shows them all. */
export type Question = {
  of: string;
  field: string;
  label: string;
  value: string;
  needed: boolean;
  hint?: string;
  /** Why the value cannot be saved as it is. */
  problem?: string;
  options?: [string, string][];
};

export function questions(x: Sorted): Question[] {
  const all: Question[] = [];
  for (const i of x.items) {
    const ask = (field: string, label: string, value: string, more: Partial<Question> = {}) => all.push({ of: i.key, field, label, value, needed: true, ...more });
    if (!i.known) {
      ask("name", "Name", i.name);
      ask("kind", "What is " + i.name + "?", i.kind, {
        options: [...i.maybe.map((k): [string, string] => ["known:" + k.id, k.name + ", already in World"]), ...KINDS],
      });
      if (!i.kind) continue;
    }
    if (i.kind === PERSON) {
      const acts = i.acts.length || i.known ? i.acts : [{ when: "", did: "" }];
      acts.forEach((a, n) => {
        ask("when" + n, "What was going on when this happened?", a.when, { hint: "When I asked for a review", problem: unclear("when", a.when) });
        ask("did" + n, "What did they do or say?", a.did, { hint: "Promised the draft by Friday", problem: unclear("did", a.did) });
      });
      if (!i.known) ask("handle", "Which email address or chat name do their messages come from?", i.handle, { hint: "An email address, or the name their messages show" });
    } else if (!i.known) {
      ask("prediction", "What do you want to predict?", i.prediction, { hint: "Will it land in June?" });
      ask("event", "What can happen to it?", i.event, { needed: false });
      ask("dependency", "What does it depend on?", i.dependency, { needed: false });
    }
  }
  const named = (key: string) => x.items.find((i) => i.key === key) ?? x.known.find((k) => k.id === key);
  for (const l of x.links) {
    const ask = (field: string, label: string, value: string, options?: [string, string][]) => all.push({ of: l.key, field, label, value, needed: true, options });
    ask("label", "How are they linked?", l.label);
    const to = named(l.to);
    ask("direction", helpOrSlow(named(l.from)?.name ?? "", to?.name ?? "", to?.kind === PERSON), l.direction, [["up", "Helps"], ["down", "Slows"]]);
    ask("strength", "How strongly?", l.strength, [["weak", "Weak"], ["medium", "Medium"], ["strong", "Strong"]]);
  }
  const subjects = (): [string, string][] => [
    ...x.items.map((i): [string, string] => [i.key, i.name]),
    ...x.known.filter((k) => !x.items.some((i) => i.known === k.id)).map((k): [string, string] => [k.id, k.name]),
  ];
  for (const d of x.decisions) {
    all.push({ of: d.key, field: "text", label: "What are you deciding?", value: d.text, needed: true });
    all.push({ of: d.key, field: "about", label: "Who or what is it about?", value: d.about, needed: true, options: subjects() });
  }
  return all;
}

/** Issue 273: "Does Dan help or slow Maya’s work?", or "Does Maya help or slow Atlas?". */
export function helpOrSlow(from: string, to: string, person: boolean): string {
  return `Does ${from || "it"} help or slow ${!to ? "the other" : person ? to + "’s work" : to}?`;
}

export const gaps = (x: Sorted) => questions(x).filter((q) => (q.needed && !q.value.trim()) || q.problem);

/** What a question is about, as a heading: a name, two names, or the decision. */
export function heading(x: Sorted, key: string): string {
  const name = (k: string) => x.items.find((i) => i.key === k)?.name ?? x.known.find((i) => i.id === k)?.name ?? "";
  const link = x.links.find((l) => l.key === key);
  return link ? `${name(link.from)} → ${name(link.to)}` : name(key) || "A decision";
}

export function fill(x: Sorted, { of, field }: Pick<Question, "of" | "field">, value: string): Sorted {
  const set = <T extends { key: string }>(list: T[]) => list.map((t) => (t.key === of ? { ...t, [field]: value } : t));
  if (x.links.some((l) => l.key === of)) return { ...x, links: set(x.links) };
  if (x.decisions.some((d) => d.key === of)) return { ...x, decisions: set(x.decisions) };
  const act = field.match(/^(when|did)(\d+)$/);
  return {
    ...x,
    items: x.items.map((i) => {
      if (i.key !== of) return i;
      if (act) {
        const acts = i.acts.length ? [...i.acts] : [{ when: "", did: "" }];
        acts[+act[2]] = { ...acts[+act[2]], [act[1]]: value, told: undefined };
        return { ...i, acts };
      }
      const same = field === "kind" && i.maybe.find((k) => value === "known:" + k.id);
      return same ? { ...i, known: same.id, name: same.name, kind: same.kind, maybe: [] } : { ...i, [field]: value };
    }),
  };
}

/** Leave something out, or one act of a person. A new item takes its links with it, and a
 * decision about it is asked again. Somebody in World stays there: only the acts go. */
export function remove(x: Sorted, key: string, act?: number): Sorted {
  if (act !== undefined || x.items.some((i) => i.key === key && i.known))
    return { ...x, items: x.items.map((i) => (i.key === key ? { ...i, acts: i.acts.filter((_, n) => act !== undefined && n !== act) } : i)) };
  return {
    ...x,
    items: x.items.filter((i) => i.key !== key),
    links: x.links.filter((l) => ![l.key, l.from, l.to].includes(key)),
    decisions: x.decisions.filter((d) => d.key !== key).map((d) => (d.about === key ? { ...d, about: "" } : d)),
  };
}

export function addDecision(x: Sorted, text: string, about = x.items.length === 1 ? x.items[0].key : ""): Sorted {
  const key = "d" + (1 + Math.max(-1, ...x.decisions.map((d) => +d.key.slice(1))));
  return { ...x, decisions: [...x.decisions, { key, text, about }] };
}
