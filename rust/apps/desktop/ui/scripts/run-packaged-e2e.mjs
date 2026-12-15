import { spawn } from "node:child_process";
import { closeSync, existsSync, mkdirSync, mkdtempSync, openSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import process from "node:process";

const port = process.env.HRAGENTS_CDP_PORT ?? "9223";
const cargoTarget = process.env.CARGO_TARGET_DIR
  ? path.resolve(process.env.CARGO_TARGET_DIR)
  : path.resolve(process.cwd(), "../../../target");
const candidates = [
  process.env.HRAGENTS_APP_EXE,
  path.join(cargoTarget, "release/hragents-desktop.exe"),
  path.join(cargoTarget, "debug/hragents-desktop.exe"),
  path.resolve(process.cwd(), "../../target/release/hragents-desktop.exe"),
].filter(Boolean);
const executable = candidates.find((candidate) => candidate && existsSync(candidate));
if (!executable) {
  console.error(
    "No packaged HRAgents binary found. Build it first (cargo build --release -p hragents-desktop) or set HRAGENTS_APP_EXE.",
  );
  process.exit(2);
}

const dataDir = process.env.HRAGENTS_E2E_DATA_DIR
  ? path.resolve(process.env.HRAGENTS_E2E_DATA_DIR)
  : mkdtempSync(path.join(tmpdir(), "hragents-packaged-e2e-"));
mkdirSync(dataDir, { recursive: true });
const appLog = openSync(path.join(dataDir, "app.log"), "a");
const child = spawn(executable, [], {
  env: {
    ...process.env,
    HRAGENTS_DATA_DIR: dataDir,
    // Lets pick_save_file skip the native dialog (undrivable via CDP)
    // and approve <dataDir>/<default name> for exports/backups.
    HRAGENTS_E2E_DATA_DIR: dataDir,
    HRAGENTS_CDP_URL: `http://127.0.0.1:${port}`,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: [
      `--remote-debugging-port=${port}`,
      "--remote-debugging-address=127.0.0.1",
      "--remote-allow-origins=*",
      "--no-sandbox",
      "--disable-gpu",
    ].join(" "),
  },
  stdio: ["ignore", appLog, appLog],
});
closeSync(appLog);
let exit = null;
child.on("exit", (code, signal) => {
  exit = { code, signal };
});

async function waitForCdp() {
  for (let attempt = 0; attempt < 120; attempt += 1) {
    if (exit) {
      throw new Error(`app exited before CDP was ready: ${JSON.stringify(exit)}`);
    }
    try {
      const response = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (response.ok) return;
    } catch {
      // The WebView2 host is still starting.
    }
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }
  throw new Error(`WebView2 CDP endpoint did not become reachable; app exit: ${JSON.stringify(exit)}`);
}

try {
  await waitForCdp();
  const test = spawn(
    process.execPath,
    [
      path.resolve(process.cwd(), "node_modules/@playwright/test/cli.js"),
      "test",
      "-c",
      "playwright.packaged.config.ts",
    ],
    {
      env: {
        ...process.env,
        HRAGENTS_CDP_URL: `http://127.0.0.1:${port}`,
        HRAGENTS_E2E_DATA_DIR: dataDir,
      },
      stdio: "inherit",
    },
  );
  const code = await new Promise((resolve) => test.on("exit", resolve));
  process.exitCode = code ?? 1;
} finally {
  child.kill();
}
