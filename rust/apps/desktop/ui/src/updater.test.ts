import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.resetModules();
  window.localStorage.clear();
});

describe("updater preferences", () => {
  it("defaults to automatic installation and persists a change", async () => {
    const updater = await import("./updater");
    expect(updater.updateSnapshot().autoInstall).toBe(true);
    updater.setAutoInstall(false);
    expect(updater.updateSnapshot().autoInstall).toBe(false);
    expect(window.localStorage.getItem("hragents.updates.auto_install")).toBe("false");
  });

  it("snoozes a version for the rest of the day", async () => {
    const updater = await import("./updater");
    expect(updater.isSnoozed("0.1.9")).toBe(false);
    updater.snoozeUpdate("0.1.9");
    expect(updater.isSnoozed("0.1.9")).toBe(true);
    expect(updater.isSnoozed("0.1.10")).toBe(false);
  });

  it("pins the missing-feed error shapes masked on non-manual checks", async () => {
    const updater = await import("./updater");
    // Shapes Tauri/updater surfaces when no release feed exists yet.
    for (const message of [
      "could not fetch update information: 404 Not Found",
      "error sending request: HTTP status client error (404 Not Found)",
      "update feed not found",
    ]) {
      expect(updater.isMissingUpdateFeedError(message), message).toBe(true);
    }
    // Real failures must never be masked as "up to date".
    for (const message of [
      "signature verification failed",
      "network timeout after 60s",
      "invalid update manifest version",
    ]) {
      expect(updater.isMissingUpdateFeedError(message), message).toBe(false);
    }
  });

  it("reports the browser preview as unsupported instead of pretending", async () => {
    const updater = await import("./updater");
    await updater.checkForUpdate();
    expect(updater.updateSnapshot().phase).toBe("unsupported");
  });
});
