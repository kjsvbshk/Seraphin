import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { SplashGate } from "./features/splash/SplashGate";
import { applyTheme, readStoredTheme } from "./ui/theme";
import "./styles/tokens.css";

// Antes del primer render, para que no haya parpadeo de tema.
applyTheme(readStoredTheme());

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <SplashGate>
      <App />
    </SplashGate>
  </React.StrictMode>,
);
