/** The asks you sent someone whose outcome is known, and how many of them they answered.
 * `timed` once enough were that how long a reply takes is theirs too. */
export type Counted = { asks: number; replies: number; timed?: boolean };

/** Where a worked-out figure starts from. `starts_from` in crates/advisor/src/runs/shown.rs
 * and the terminal write the same words. Change them together. */
export const startsFrom = (counted?: Counted | null) =>
  counted ? "from the " + counted.asks + " messages you sent only to them" : "your starting estimate";

type Lead = { stated?: { counted?: Counted | null } | null };

/** The counts a comparison starts from, when it starts from the person's own answers. */
export const countedIn = (choices: { lead: Lead }[]) => choices.find((c) => c.lead.stated?.counted)?.lead.stated?.counted;
