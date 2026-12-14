import { Link } from "../../app/Link";
import { key, sentence } from "./shared";

export type Source = {
  from?: string | null;
  source?: string | null;
  at: string;
  record?: string;
  situation?: string;
};

// Card summaries use UTC dates. Keep each quote on the same day as its summary.
export const evidenceDay = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeZone: "UTC" });

export function sourceLabel(c: Source) {
  const sender = c.from === "me" ? "You" : c.from && sentence(c.from);
  return [sender, c.source, evidenceDay.format(new Date(c.at))].filter(Boolean).join(" · ");
}

/** Only the link target needs the internal key. */
export function Citation({ source, number }: { source: Source | null; number?: number }) {
  const label = (number ? "Source " + number + " · " : "") + (source ? sourceLabel(source) : "Record unavailable");
  if (source?.situation) return <Link href={"/s/" + key(source.situation)}>{label}</Link>;
  if (source?.record) return <Link href={"/sources?record=" + key(source.record)}>{label}</Link>;
  return <>{label}</>;
}
