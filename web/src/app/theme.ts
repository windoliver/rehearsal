// Only a display preference is stored, never a workspace name or its contents.
const key = "rehearsal.theme";

export function loadTheme() {
  let theme = "dark";
  try {
    if (localStorage.getItem(key) === "light") theme = "light";
  } catch { /* Private browsing may disable storage. */ }
  document.documentElement.dataset.theme = theme;
}

export function toggleTheme() {
  const root = document.documentElement;
  const theme = root.dataset.theme === "dark" ? "light" : "dark";
  root.dataset.theme = theme;
  try {
    localStorage.setItem(key, theme);
  } catch { /* Keep the current tab usable without persistence. */ }
}
