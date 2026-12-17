import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // Backend (Rust server from C1 / legacy Node harness) origin for dev.
  // Production serves the SPA same-origin; VITE_API_BASE splits the API host.
  server: {
    port: 5173,
    host: "127.0.0.1",
    proxy: {
      "/api": {
        target: "http://127.0.0.1:18741",
        changeOrigin: true,
      },
    },
  },
  preview: {
    port: 5174,
    host: "127.0.0.1",
  },
  build: {
    target: "chrome120",
    minify: "oxc",
    sourcemap: false,
  },
});
