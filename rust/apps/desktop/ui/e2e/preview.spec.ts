import { expect, test } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

test("preview loads with zero serious axe issues @a11y", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".brand-name")).toHaveText("HRAgents", {
    timeout: 15000,
  });
  await expect(page.getByRole("navigation", { name: "Primary" })).toBeVisible();
  const results = await new AxeBuilder({ page }).analyze();
  const serious = results.violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect(serious).toEqual([]);
});

test("every surface has zero serious axe issues @a11y", async ({ page }) => {
  await page.goto("/");
  for (const label of ["Hire", "People", "Pay", "Attendance", "Reports", "Ask", "Settings"]) {
    await page.locator(".nav-item", { hasText: label }).click();
    await page.waitForTimeout(400);
    const results = await new AxeBuilder({ page }).analyze();
    const serious = results.violations.filter(
      (violation) => violation.impact === "serious" || violation.impact === "critical",
    );
    expect(serious, label).toEqual([]);
  }
});

test("creates a job from the Hire surface", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Hire" }).click();
  await page.getByRole("button", { name: "New job" }).click();
  await page.getByLabel("Job title").fill("Finance Staff");
  await page.getByLabel("Org unit").fill("Finance");
  await page.getByRole("button", { name: "Create job" }).click();
  await expect(page.getByRole("button", { name: "Finance Staff" })).toBeVisible();
});

test("theme and language controls update the shell", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Settings" }).click();
  await page.getByLabel("Theme").selectOption("dark");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByLabel("Language").selectOption("id");
  await expect(page.locator(".nav-item", { hasText: "Gaji" })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "id");
});

test("dark theme loads and has zero serious axe issues @a11y", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("hragents.theme", "dark"));
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  const results = await new AxeBuilder({ page }).analyze();
  const serious = results.violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect(serious).toEqual([]);
});
