import type { Page } from "@playwright/test";

/**
 * From the first level of the map, through a group, to one of its entities (#164). A world
 * of twelve things or fewer draws them by name on the first level, with no group (#265).
 */
export async function walkTo(page: Page, group: string, name: string) {
  const map = page.getByRole("region", { name: "Knowledge map" });
  const bubble = map.getByRole("link", { name: new RegExp(`^${group}, `) });
  const drawn = map.getByRole("group", { name: "Map", exact: true }).getByRole("link", { name, exact: true });
  await bubble.or(drawn).first().waitFor();
  if (await drawn.count()) return drawn.click();
  await bubble.click();
  await map.getByRole("group", { name: group, exact: true }).getByRole("link", { name, exact: true }).click();
}

/** The other views of the map and its filters are behind one button. */
export const moreViews = (page: Page) =>
  page.getByRole("region", { name: "Knowledge map" }).getByRole("button", { name: "More views" }).click();

/** Opens a part of Compare that is folded to its title. */
export const unfold = (page: Page, id: string) => page.locator(`[data-panel="${id}"] > summary`).click();

/** A search of the map for one entity. It opens on what is around the entity. */
export async function searchFor(page: Page, name: string) {
  const map = page.getByRole("region", { name: "Knowledge map" });
  await map.getByRole("searchbox").fill(name);
  await map.getByRole("button", { name: "Show " + name, exact: true }).click();
}
