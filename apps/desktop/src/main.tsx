import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app";
import { listen } from "./lib/live";
import "./styles.css";

void listen();
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
