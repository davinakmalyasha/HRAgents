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

  // HR review gate: payroll is blocked until tables are verified and a named
  // accountant review is recorded. The exported packet is the hand-off.
  await page.getByRole("button", { name: "Pay" }).click();
  await expect(page.getByRole("heading", { name: "Pay" })).toBeVisible();
  await expect(page.getByText("7 review(s) required")).toBeVisible();
  await page.getByRole("button", { name: "Review packet" }).first().click();
  await expect(page.getByRole("heading", { name: "Statutory review packet" })).toBeVisible();
  const packet = `${process.env.HRAGENTS_E2E_DATA_DIR ?? "."}/statutory-review.xlsx`;
  await page.getByLabel("Destination path").fill(packet);
  await page.getByRole("button", { name: "Export packet" }).click();
  await expect(page.getByText(/Wrote .*statutory-review\.xlsx/)).toBeVisible();
  await page.getByRole("button", { name: "Close", exact: true }).click();

  await page.getByRole("button", { name: "Load demo shapes" }).click();
  await page.getByRole("button", { name: "Rate tables" }).click();
  const rates = page.getByRole("dialog", { name: "Statutory rate tables" });
  await expect(rates).toBeVisible();
  await rates.getByRole("button", { name: "Verify" }).first().click();
  await rates.getByLabel("Source note").fill("clean-runner source note");
  await rates.getByLabel("Confirm your password").fill("correct horse battery staple");
  await rates.getByRole("button", { name: "Verify table" }).click();
  await expect(rates.getByText(/Table verified and audited/)).toBeVisible();
  await rates.getByRole("button", { name: "Record review" }).first().click();
  const review = page.getByRole("dialog", { name: "Record accountant review" });
  await expect(review).toBeVisible();
  await review.getByLabel("Reviewer name").fill("Clean runner fixture");
  await review.getByLabel("Firm").fill("HRAgents CI");
  await review.getByLabel("Reference").fill("CI-FIXTURE-NOT-REAL");
  await review.getByLabel("Your password").fill("correct horse battery staple");
  await review.getByRole("button", { name: "Record review" }).click();
  await expect(review).toBeHidden();
  await rates.getByRole("button", { name: "Close dialog" }).click();

  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByLabel("Language").selectOption("id");
  await expect(page.getByRole("button", { name: /Gaji/ })).toBeVisible();
  await page.getByLabel("Bahasa").selectOption("en");
  await expect(page.getByRole("button", { name: "Pay" })).toBeVisible();

  await page.getByRole("button", { name: "Lock" }).click();
  await expect(page.getByText("HRAgents is locked")).toBeVisible();
  await page.locator('input[type="password"]:visible').fill("correct horse battery staple");
  await page.getByRole("button", { name: "Unlock" }).click();
  await expect(page.getByRole("navigation", { name: "Primary" })).toBeVisible();

  await browser.close();
});
