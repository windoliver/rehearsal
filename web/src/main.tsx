import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./styles";
import { App } from "./app/App";
import { isLive } from "./data/source";
import { loadTheme } from "./app/theme";

if (isLive()) loadTheme();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
