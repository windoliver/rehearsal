import { expect, type Page } from "@playwright/test";

// The app remembers its own theme. A browser color preference alone
// leaves both recordings dark. Check what the user actually sees.
export async function shotTheme(page: Page, theme: "dark" | "light") {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const html = page.locator("html");
  if (await html.getAttribute("data-theme") !== theme) {
    await page.getByRole("button", { name: "Commands", exact: true }).click();
    const input = page.getByRole("textbox", { name: "Command", exact: true });
    await input.fill("/theme");
    await input.press("Enter");
  }
  await expect(html).toHaveAttribute("data-theme", theme);
  await expect(html).toHaveCSS("color-scheme", theme);
}
