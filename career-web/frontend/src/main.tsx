import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { registerPWA } from "./pwa";
import "./styles.css";

registerPWA();

const rootElement = document.getElementById("root");
if (!rootElement) throw new Error("Elemen root tidak ditemukan");

createRoot(rootElement).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
