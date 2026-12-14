import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
// Fonts are bundled with the screens; nothing is fetched from another host.
import "@fontsource-variable/archivo/wdth.css";
import "@fontsource/ibm-plex-sans/latin-400.css";
import "@fontsource/ibm-plex-sans/latin-400-italic.css";
import "@fontsource/ibm-plex-sans/latin-500.css";
import "@fontsource/ibm-plex-sans/latin-600.css";
import "@fontsource/ibm-plex-mono/latin-400.css";
import "@fontsource/ibm-plex-mono/latin-500.css";
import "./styles/tokens.css";
import "./styles/app.css";
import "./styles/motion.css";
import "./styles/crystal.css";
import { App } from "./app/App";
import { isLive } from "./data/source";
import { loadTheme } from "./app/theme";

if (isLive()) loadTheme();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
