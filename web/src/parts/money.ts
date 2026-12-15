/** Writes an amount in its currency's own format: to the cent where it has cents, or in
 * whole units. */
export function currencyFormat(unit: string, whole = false) {
  const format = new Intl.NumberFormat(undefined, {
    style: "currency",
    currency: unit,
    ...(whole && { maximumFractionDigits: 0 }),
  });
  // An exact decimal string is rounded as written, not through a float. Intl takes one;
  // its types for ES2022 do not say so.
  return (amount: string | number) => format.format(amount as number);
}

/** A range in whole units, or to the cent when whole units would hide that its ends
 * differ. Equal ends are one value. */
export function moneyRange(lo: string, hi: string, unit: string): string {
  for (const write of [currencyFormat(unit, true), currencyFormat(unit)]) {
    if (write(lo) !== write(hi)) return `${write(lo)} to ${write(hi)}`;
  }
  return currencyFormat(unit)(lo);
}
