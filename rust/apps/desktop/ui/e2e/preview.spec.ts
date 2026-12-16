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

test("every surface has zero serious axe issues in dark theme @a11y", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("hragents.theme", "dark"));
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  for (const label of ["Hire", "People", "Pay", "Attendance", "Reports", "Ask", "Settings"]) {
    await page.locator(".nav-item", { hasText: label }).click();
    await page.waitForTimeout(400);
    const results = await new AxeBuilder({ page }).analyze();
    const serious = results.violations.filter(
      (violation) => violation.impact === "serious" || violation.impact === "critical",
    );
    expect(
      serious.map((violation) => ({ id: violation.id, nodes: violation.nodes.map((node) => node.target) })),
      label,
    ).toEqual([]);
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

test("pay review packet and accountant attestation are reachable", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Pay" }).click();
  await page.getByRole("button", { name: "Review packet", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Statutory review packet" })).toBeVisible();
  await page.getByRole("button", { name: "Export packet" }).click();
  await expect(page.getByText(/Wrote statutory-review\.xlsx/)).toBeVisible();
  await page.getByRole("button", { name: "Close", exact: true }).click();

  await page.getByRole("button", { name: "Load demo shapes" }).click();
  // Seeding demo tables is fenced behind a confirmation warning.
  await expect(page.getByRole("dialog", { name: "Load demo rate tables?" })).toBeVisible();
  await page.getByRole("dialog", { name: "Load demo rate tables?" }).getByRole("button", { name: "Load demo shapes" }).click();
  await page.getByRole("button", { name: "Rate tables" }).click();
  await expect(page.getByRole("heading", { name: "Statutory rate tables" })).toBeVisible();
  // Demo tables seed UNVERIFIED (production parity): verify one first,
  // only then does its Record-review action appear.
  const tablesDialog = page.getByRole("dialog", { name: "Statutory rate tables" });
  await tablesDialog.getByRole("button", { name: "Verify", exact: true }).first().click();
  await page.getByLabel("Source note").fill("Preview source regulation");
  await page.getByLabel("Confirm your password").fill("preview-password");
  await tablesDialog.getByRole("button", { name: "Verify table" }).click();
  await tablesDialog.getByRole("button", { name: "Record review" }).first().click();
  const review = page.getByRole("dialog", { name: "Record accountant review" });
  await expect(review).toBeVisible();
  await review.getByLabel("Reviewer name").fill("Preview reviewer");
  await review.getByLabel("Firm").fill("Preview firm");
  await review.getByLabel("Reference").fill("PREVIEW-REF");
  await review.getByLabel("Your password").fill("preview-password");
  await review.getByRole("button", { name: "Record review" }).click();
  await expect(review).toBeHidden();
});

test("employee retention preview explains residual evidence", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Settings" }).click();
  await page.getByRole("tab", { name: "Backup, audit & compliance" }).click();
  await page.getByRole("button", { name: "Review", exact: true }).first().click();
  await expect(page.getByRole("heading", { name: /Retention review/ })).toBeVisible();
  await expect(page.getByText(/Signed payroll snapshots retain/)).toBeVisible();
  await expect(page.getByLabel("Type employee number")).toBeVisible();
  await expect(page.getByLabel("Archive destination")).toBeVisible();
});

test("theme and language controls update the shell", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Settings" }).click();
  const appearance = page.locator("section", { hasText: "Appearance" }).first();
  await appearance.getByLabel("Theme").selectOption("dark");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByLabel("Language").selectOption("id");
  await expect(page.locator(".nav-item", { hasText: "Gaji" })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "id");
});

test("provider setup then assistant bubble answers from any surface", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Settings" }).click();
  await page.getByRole("tab", { name: "Provider", exact: true }).click();
  // Step 1: pick OpenCode Go.
  await page.getByRole("button", { name: /OpenCode Go/ }).first().click();
  // Step 2: paste key, consent — the model list loads itself, then save.
  await page.getByPlaceholder("OpenCode Go key").fill("test-key");
  await page.getByText("I understand prompts").click();
  await expect(page.getByLabel(/Model \(live\)/)).toBeVisible({ timeout: 15000 });
  await page.getByRole("button", { name: /Save provider/ }).click();
  await expect(page.getByText(/Current: opencode_go/).first()).toBeVisible({ timeout: 15000 });
  // The bubble answers from any surface once the provider is saved.
  await page.locator(".nav-item", { hasText: "Today" }).click();
  await page.locator(".ask-fab").click();
  await expect(page.locator(".ask-dock")).toBeVisible();
  await page.getByPlaceholder(/Ask about/i).fill("What is our headcount?");
  await page.keyboard.press("Enter");
  await expect(page.locator(".ask-dock")).toContainText("Preview agent reply", { timeout: 15000 });
  await expect(page.locator(".ask-dock input").first()).toBeVisible();
  // The agent drafts the action, the human confirms, the record is written.
  await page.getByPlaceholder(/Ask about/i).fill("Record 3 days of annual leave for Ayu starting Dec 7");
  await page.keyboard.press("Enter");
  await expect(page.locator(".ask-dock")).toContainText("Record leave", { timeout: 15000 });
  await page.getByRole("button", { name: /Confirm and do it/ }).click();
  await expect(page.locator(".ask-dock")).toContainText("Leave recorded", { timeout: 15000 });
});

test("external-gates settings cards save provider config", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Settings" }).click();
  await page.getByRole("tab", { name: /Email/ }).click();
  await expect(page.getByRole("heading", { name: "WhatsApp/SMS gateway" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Psych-test provider" })).toBeVisible();
  // Wait for the initial config query + one-time adoption before editing.
  await expect(page.getByText("Twilio token not set").first()).toBeVisible();

  // Messaging gateway: Twilio config with a sealed token saves through the mock.
  await page.getByRole("combobox", { name: "Provider", exact: true }).selectOption("twilio");
  await page.getByLabel("Twilio account SID").fill("ACpreviewfixture0000000000000001");
  await page.getByLabel("SMS sender number").fill("+628123456789");
  await page.getByLabel("WhatsApp sender number").fill("+628123456789");
  await page.getByLabel("Twilio auth token (sealed)").fill("preview-twilio-token");
  await page.getByRole("button", { name: "Save messaging settings" }).click();
  await expect(page.getByText("Messaging settings saved.")).toBeVisible();
  await expect(page.getByText("Twilio token configured").first()).toBeVisible();

  // Psych-test provider: id + cutoffs + sealed secret save through the mock.
  await page.getByLabel("Provider ID").fill("psikotes-preview");
  await page.getByLabel("Minimum aptitude (basis points, optional)").fill("6500");
  await page.getByLabel("Provider secret (sealed)").fill("preview-shared-secret");
  await page.getByRole("button", { name: "Save psych-test settings" }).click();
  await expect(page.getByText("Psych-test provider settings saved.")).toBeVisible();
  await expect(page.getByText("Provider secret configured").first()).toBeVisible();

  const results = await new AxeBuilder({ page }).analyze();
  const serious = results.violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect(serious).toEqual([]);
});

test("job board export generates a feed from open jobs", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Hire" }).click();
  await page.getByRole("button", { name: "Backend Engineer", exact: true }).first().click();
  await page.getByRole("button", { name: "Export to job board" }).click();
  const dialog = page.getByRole("dialog", { name: "Export to job board" });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Company name").fill("Nusantara Labs");
  await dialog.getByLabel("Apply base URL").fill("https://careers.example.com");
  await dialog.getByRole("combobox", { name: "Board format", exact: true }).selectOption("generic_json");
  await dialog.getByRole("button", { name: "Export to job board" }).click();
  await expect(dialog.getByText("1 job(s) exported")).toBeVisible();
  await expect(dialog.getByLabel("Feed payload")).toHaveValue(/Backend Engineer/);
  await dialog.getByRole("button", { name: "Close dialog" }).click();
});

test("candidate async interview: draft, approve, send the one-time invite", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Hire" }).click();
  await page.getByRole("button", { name: "Backend Engineer", exact: true }).first().click();
  await expect(page.getByText("Candidate interviews (async)")).toBeVisible();
  await page.getByRole("button", { name: "New interview" }).click();
  const dialog = page.getByRole("dialog", { name: "New async interview" });
  await expect(dialog).toBeVisible();
  const texts = dialog.getByLabel("Question text");
  await expect(texts).toHaveCount(3);
  await texts.nth(0).fill("Ceritakan pengalaman backend Anda.");
  await texts.nth(1).fill("Bagaimana Anda menangani insiden produksi?");
  await texts.nth(2).fill("Mengapa Anda tertarik dengan posisi ini?");
  await dialog.getByRole("button", { name: "Create draft" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText("Interview draft created.")).toBeVisible();
  await page.getByRole("button", { name: "Approve", exact: true }).click();
  const approve = page.getByRole("dialog", { name: "Approve interview draft" });
  await expect(approve).toBeVisible();
  await approve.getByLabel("Confirm your password").fill("preview-password");
  await approve.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(approve).toBeHidden();
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByText("One-time invitation link")).toBeVisible();
  await expect(page.getByLabel("Invitation path")).toHaveValue(/\/candidate-interview\?token=/);
  await expect(page.getByLabel("Invitation token")).toHaveValue(/^[0-9a-f]{64}$/);
});

test("document vault replaces a file with a reason", async ({ page }) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Documents" }).click();
  await page.getByRole("button", { name: "Replace file" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Replace document" });
  await expect(dialog).toBeVisible();
  await dialog.locator('input[type="file"]').setInputFiles({
    name: "KTP-baru.pdf",
    mimeType: "application/pdf",
    buffer: Buffer.from("replacement scan bytes"),
  });
  await expect(dialog.getByLabel("Filename")).toHaveValue("KTP-baru.pdf");
  await dialog
    .getByLabel("Reason for replacing")
    .fill("Scan lama buram, diganti salinan yang jelas");
  await dialog.getByRole("button", { name: "Replace document" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText("Document replaced.")).toBeVisible();
});

test("draft a WhatsApp message and send it via the messaging gateway", async ({ page }) => {
  // Enable the Twilio gateway with a sealed token in Settings first.
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Settings" }).click();
  await page.getByRole("tab", { name: /Email/ }).click();
  // Wait for the initial messaging_config query + adoption before editing.
  await expect(page.getByText("Twilio token not set").first()).toBeVisible();
  await page.getByRole("checkbox", { name: "Enable messaging gateway" }).check();
  await page.getByLabel("Twilio account SID").fill("ACpreviewfixture0000000000000001");
  await page.getByLabel("SMS sender number").fill("+628123456789");
  await page.getByLabel("WhatsApp sender number").fill("+628123456789");
  await page.getByLabel("Twilio auth token (sealed)").fill("preview-twilio-token");
  await page.getByRole("button", { name: "Save messaging settings" }).click();
  await expect(page.getByText("Messaging settings saved.")).toBeVisible();

  // Draft a WhatsApp message for the seeded application and send it.
  await page.locator(".nav-item", { hasText: "Hire" }).click();
  await page.getByRole("button", { name: "Backend Engineer", exact: true }).first().click();
  await page.locator("#hire-messages").getByRole("button", { name: "Draft message" }).click();
  const draft = page.getByRole("dialog", { name: "Draft a message" });
  await expect(draft).toBeVisible();
  await draft.getByRole("combobox", { name: "Channel", exact: true }).selectOption("whatsapp");
  await draft
    .getByRole("textbox", { name: "Body", exact: true })
    .fill("Halo Dimas, kami mengundang Anda untuk wawancara tahap berikutnya.");
  await draft.getByRole("button", { name: "Save draft" }).click();
  await expect(draft).toBeHidden();
  await page
    .getByRole("button", { name: "Send via WhatsApp" })
    .first()
    .click();
  const send = page.getByRole("dialog", { name: "Send message via WhatsApp" });
  await expect(send).toBeVisible();
  await send.getByLabel("Confirm your password").fill("preview-password");
  await send.getByRole("button", { name: "Send via WhatsApp" }).click();
  await expect(send).toBeHidden();
  await expect(page.getByText("Message sent via WhatsApp.")).toBeVisible();
});

test("dark theme loads and has zero serious axe issues @a11y", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("hragents.theme", "dark"));
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  const results = await new AxeBuilder({ page }).analyze();
  const serious = results.violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect(serious).toEqual([]);
});

// The signed-out screens get their own pass: they reuse a fixed dark brand
// panel, and a theme token that flips with the theme once made that panel
// light while its text stayed light. Contrast is asserted explicitly rather
// than trusting the general rule.
for (const theme of ["light", "dark"] as const) {
  for (const [route, name] of [
    ["/?login", "sign-in"],
    ["/?recover", "recovery"],
  ] as const) {
    test(`${theme} ${name} screen keeps readable contrast @a11y`, async ({ page }) => {
      await page.addInitScript((value) => localStorage.setItem("hragents.theme", value), theme);
      await page.goto(route);
      await expect(page.locator(".login-brand")).toBeVisible();
      const results = await new AxeBuilder({ page })
        .withRules(["color-contrast"])
        .analyze();
      expect(
        results.violations.map((violation) => ({
          id: violation.id,
          nodes: violation.nodes.map((node) => node.target),
        })),
      ).toEqual([]);
    });
  }
}
