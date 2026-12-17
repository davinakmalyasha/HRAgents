// PWA registration (production build only), install prompt, and update flow.
// Communication with React goes through window events so this module stays
// framework-free:
//   "karier:install-available"  -> header shows the install button
//   "karier:sw-update"          -> App shows an update toast
//   "karier:installed"          -> tidiness hook (optional)

interface BeforeInstallPromptEvent extends Event {
  prompt: () => Promise<void>;
  userChoice: Promise<{ outcome: "accepted" | "dismissed" }>;
}

const INSTALL_EVENT = "karier:install-available";
const UPDATE_EVENT = "karier:sw-update";
const INSTALLED_EVENT = "karier:installed";

let deferredPrompt: BeforeInstallPromptEvent | null = null;
let waitingWorker: ServiceWorker | null = null;
let updateReloadArmed = false;

export function canInstall(): boolean {
  return deferredPrompt !== null;
}

export async function promptInstall(): Promise<"accepted" | "dismissed" | "unavailable"> {
  if (!deferredPrompt) return "unavailable";
  const promptEvent = deferredPrompt;
  deferredPrompt = null;
  await promptEvent.prompt();
  const choice = await promptEvent.userChoice;
  return choice.outcome;
}

export function applySwUpdate(): void {
  if (!waitingWorker) return;
  updateReloadArmed = true;
  waitingWorker.postMessage({ type: "SKIP_WAITING" });
}

function notifyUpdate(): void {
  window.dispatchEvent(new CustomEvent(UPDATE_EVENT));
}

function onBeforeInstallPrompt(event: Event): void {
  event.preventDefault();
  deferredPrompt = event as BeforeInstallPromptEvent;
  window.dispatchEvent(new CustomEvent(INSTALL_EVENT));
}

function onAppInstalled(): void {
  deferredPrompt = null;
  window.dispatchEvent(new CustomEvent(INSTALLED_EVENT));
}

export function registerPWA(): void {
  if (!import.meta.env.PROD) return;
  if (!("serviceWorker" in navigator)) return;

  window.addEventListener("beforeinstallprompt", onBeforeInstallPrompt);
  window.addEventListener("appinstalled", onAppInstalled);

  navigator.serviceWorker
    .register("/sw.js")
    .then((registration) => {
      if (registration.waiting && navigator.serviceWorker.controller) {
        waitingWorker = registration.waiting;
        notifyUpdate();
      }
      registration.addEventListener("updatefound", () => {
        const installing = registration.installing;
        if (!installing) return;
        installing.addEventListener("statechange", () => {
          if (installing.state === "installed" && navigator.serviceWorker.controller) {
            waitingWorker = registration.waiting ?? installing;
            notifyUpdate();
          }
        });
      });
    })
    .catch(() => {
      // A failed SW registration must never break the app.
    });

  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (!updateReloadArmed) return;
    updateReloadArmed = false;
    window.location.reload();
  });
}

export { INSTALL_EVENT, UPDATE_EVENT, INSTALLED_EVENT };
