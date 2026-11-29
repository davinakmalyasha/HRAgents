import { test, expect, chromium } from "@playwright/test";

test("packaged app: first run, Today, lock, and unlock", async () => {
  const cdp = process.env.HRAGENTS_CDP_URL ?? "http://127.0.0.1:9223";
  const browser = await chromium.connectOverCDP(cdp);
  const context = browser.contexts()[0];
  const page = context.pages()[0] ?? (await context.newPage());
  await page.waitForLoadState("domcontentloaded");

  await page.getByLabel("Company name").fill("Nusantara Labs");
  await page.getByLabel("Your name").fill("Rina");
  await page.getByLabel("Username").fill("rina");
  await page.getByLabel("Password", { exact: true }).fill("correct horse battery staple");
  await page.getByLabel("Confirm password").fill("correct horse battery staple");
  await page.getByRole("button", { name: "Create installation" }).click();

  await page.getByText("Store your recovery key").waitFor();
  await page.getByLabel(/I stored this key offline/).check();
  await page.getByRole("button", { name: "Enter HRAgents" }).click();

  await expect(page.getByRole("heading", { name: "Today" })).toBeVisible();
  await page.getByRole("button", { name: "Hire" }).click();
  await expect(page.getByRole("heading", { name: "Hire" })).toBeVisible();

  await page.getByRole("button", { name: "Lock" }).click();
  await page.getByLabel("Password", { exact: false }).fill("correct horse battery staple");
  await page.getByRole("button", { name: "Unlock" }).click();
  await expect(page.getByRole("heading", { name: "Hire" })).toBeVisible();

  await browser.close();
});
