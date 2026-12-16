import { Link } from "../../app/Link";
import { day } from "../../time";
import { key, sentence } from "./shared";

export type Source = {
  from?: string | null;
  source?: string | null;
  at: string;
  record?: string;
  situation?: string;
  /** A decision's words, which name it in a note's sources in place of its record (#265). */
  words?: string;
};

export function sourceLabel(c: Source) {
  // An address is shown as written: "maya@example.org", never "Maya@example.org" (issue 275).
  const sender = c.from === "me" ? "You" : c.from?.includes("@") ? c.from : c.from && sentence(c.from);
  return [sender, c.source, c.words && "“" + c.words + "”", day(c.at)].filter(Boolean).join(" · ");
}

/** Only the link target needs the internal key. */
export function Citation({ source, number }: { source: Source | null; number?: number }) {
  const label = (number ? "Source " + number + " · " : "") + (source ? sourceLabel(source) : "Record unavailable");
  if (source?.situation) return <Link href={"/s/" + key(source.situation)}>{label}</Link>;
  if (source?.record) return <Link href={"/sources?record=" + key(source.record)}>{label}</Link>;
  return <>{label}</>;
}
