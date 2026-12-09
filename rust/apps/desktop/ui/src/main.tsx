import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App } from "./App";
import { UpdateHost } from "./components/UpdateHost";
import { ToastProvider } from "./components/ui";
import { LanguageProvider, ThemeProvider } from "./i18n";
// Bundled fonts (the design system names Inter + JetBrains Mono; they
// were referenced in styles.css but never actually loaded, so every
// install silently fell back to system fonts).
import "@fontsource/inter/400.css";
import "@fontsource/inter/500.css";
import "@fontsource/inter/600.css";
import "@fontsource/inter/700.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/600.css";
import "./styles.css";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: false,
      refetchOnWindowFocus: false,
      // Local SQLite reads are fast, but switching surfaces should reuse the
      // last snapshot instead of re-running every IPC query on each visit.
      staleTime: 10_000,
    },
  },
});

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <ThemeProvider>
        <LanguageProvider>
          <ToastProvider>
            <App />
            <UpdateHost />
          </ToastProvider>
        </LanguageProvider>
      </ThemeProvider>
    </QueryClientProvider>
  </StrictMode>,
);
