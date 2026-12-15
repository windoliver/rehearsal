import { Fragment } from "react";
import { plain } from "../time";
import type { Line } from "../view";

/** Words with quoted evidence marked apart, and each time in the reader's zone. */
export function Rich({ value }: { value: Line | undefined }) {
  if (!value || typeof value === "string") return value;
  return value.map((part, i) =>
    typeof part === "object" && "quote" in part ? (
      <q key={i} className="ev">{part.quote}</q>
    ) : (
      <Fragment key={i}>{plain([part])}</Fragment>
    ),
  );
}
