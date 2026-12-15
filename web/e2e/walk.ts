import type { Page } from "@playwright/test";

/** From the first level of the map, through a group, to one of its entities (#164). */
export async function walkTo(page: Page, group: string, name: string) {
  const map = page.getByRole("region", { name: "Knowledge map" });
  await map.getByRole("link", { name: new RegExp(`^${group}, `) }).click();
  await map.getByRole("group", { name: group, exact: true }).getByRole("link", { name, exact: true }).click();
}

/** A search of the map for one entity. It opens on what is around the entity. */
export async function searchFor(page: Page, name: string) {
  const map = page.getByRole("region", { name: "Knowledge map" });
  await map.getByRole("searchbox").fill(name);
  await map.getByRole("button", { name: "Show " + name, exact: true }).click();
}
