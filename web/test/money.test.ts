import { expect, test } from "vitest";
import { currencyFormat, moneyRange } from "../src/parts/money";

// #203. The server sends exact decimal strings; the screens round only what they draw.

test("an amount is written to its currency's precision", () => {
  expect(currencyFormat("USD")("155.075")).toBe("$155.08");
  expect(currencyFormat("USD")("-12.5")).toBe("-$12.50");
  expect(currencyFormat("JPY")("6845.3")).toBe("¥6,845");
});

test("rounding starts from the exact string, not a float", () => {
  expect(currencyFormat("USD")("9007199254740993.01")).toBe("$9,007,199,254,740,993.01");
});

test("a range is rounded to whole units", () => {
  expect(moneyRange("5088.088", "6822.749", "USD")).toBe("$5,088 to $6,823");
});

test("a range with equal ends is one value", () => {
  expect(moneyRange("6845.3", "6845.3", "USD")).toBe("$6,845.30");
  expect(moneyRange("6845.30", "6845.3", "USD")).toBe("$6,845.30");
});

test("ends that differ by less than a unit keep their cents", () => {
  expect(moneyRange("94.1", "94.4", "USD")).toBe("$94.10 to $94.40");
});
