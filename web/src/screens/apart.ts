// Two people that never deal with each other in the records and are tied all the same: by what both
// are on, or by how your agent read them. The map draws that line dotted, so that it is not
// taken for contact. It is worked out, and no simulation reads it.
import type { Graph, GraphLink, GraphNode, Linked } from "../view";

export const APART = "No direct contact";
/** Only somebody can be in contact, or out of it. A project is neither. */
export const isSomebody = (n?: Pick<GraphNode, "kind">) => n?.kind === "person";
/** What the line does not say, beside what it does. */
export const worked = (who: string) => `Worked out from the records. None shows ${who} dealing with each other directly.`;

/** You stated none of the links between them, and no record has them both. */
export const isApart = (links: Pick<GraphLink | Linked, "known" | "records">[]) =>
  links.every((l) => l.known === "observed" && !l.records);

/** Two people on one thing, with their links to it. */
export interface Through {
  ends: [GraphNode, GraphNode];
  on: GraphNode;
  links: [GraphLink, GraphLink];
}

/** The people who are on the same thing, a pair once for each. A thing that a crowd is on
 * ties no two of them, and neither does a link you have not confirmed. */
export function through(graph: Graph, visible: Map<string, GraphNode>): Through[] {
  const on = new Map<string, { thing: GraphNode; by: Map<string, { who: GraphNode; link: GraphLink }> }>();
  for (const link of graph.links) {
    const ends = [visible.get(link.from), visible.get(link.to)];
    const who = ends.find(isSomebody);
    const thing = ends.find((n) => n && !isSomebody(n));
    if (!link.drawn || !who || !thing || who.you || link.known === "assumed" || isApart([link])) continue;
    const here = on.get(thing.id) ?? { thing, by: new Map() };
    if (!here.by.has(who.id)) here.by.set(who.id, { who, link });
    on.set(thing.id, here);
  }
  return [...on.values()].filter(({ by }) => by.size <= graph.caps.crowd).flatMap(({ thing, by }) => {
    const all = [...by.values()];
    return all.flatMap((a, n) => all.slice(n + 1).map((b): Through => ({ ends: [a.who, b.who], on: thing, links: [a.link, b.link] })));
  });
}
