/** Same local clock and ordering as the Ledger's format::moment.
 * Leave an actual calendar date alone, including west of Greenwich. */
export function localMoment(value: string) {
  if (!value || !value.includes("T")) return value;
  const d = new Date(value);
  if (!Number.isFinite(d.getTime())) return value;
  const year = d.getFullYear() === new Date().getFullYear() ? "" : " " + d.getFullYear();
  const day = d.toLocaleDateString("en", { weekday: "short" });
  const month = d.toLocaleDateString("en", { month: "short" });
  return day + " " + d.getDate() + " " + month + year + " " + d.toTimeString().slice(0, 5);
}
