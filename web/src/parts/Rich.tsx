import { Fragment } from "react";
import { date, day } from "../app/time";
import type { Line } from "../view";

/** Words with quoted evidence marked apart, and each time in the reader's zone. */
export function Rich({ value }: { value: Line | undefined }) {
  if (!value || typeof value === "string") return value;
  return value.map((part, i) =>
    typeof part === "object" && "quote" in part ? (
      <q key={i} className="ev">{part.quote}</q>
    ) : (
      <Fragment key={i}>{typeof part === "string" ? part : "at" in part ? date(part.at) : day(part.on)}</Fragment>
    ),
  );
}
