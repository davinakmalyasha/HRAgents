import { test, expect, chromium, type Page } from "@playwright/test";
import https from "node:https";

const PASSWORD = "correct horse battery staple";

function businessToday(): string {
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Jakarta",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(new Date());
}

const TODAY = businessToday();
const MONTH_START = `${TODAY.slice(0, 7)}-01`;
const LAST_YEAR = `${Number(TODAY.slice(0, 4)) - 1}-03-10`;

function step(name: string): void {
  console.log(`HR E2E: ${name}`);
}

async function openSurface(page: Page, name: string): Promise<void> {
  await page.getByRole("button", { name, exact: true }).click();
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
}

async function addEmployee(
  page: Page,
  employee: {
    no: string;
    name: string;
    title: string;
    unit: string;
    email: string;
    hireDate: string;
    ptkp: string;
    dependents: number;
    jkk: string;
    base: number;
    fixed?: number;
  },
): Promise<void> {
  await openSurface(page, "People");
  await page.getByRole("button", { name: "Add an employee" }).click();
  const dialog = page.getByRole("dialog", { name: "Add an employee" });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Employee number").fill(employee.no);
  await dialog.getByLabel("Full name").fill(employee.name);
  await dialog.getByLabel("Job title").fill(employee.title);
  await dialog.getByLabel("Org unit").fill(employee.unit);
  await dialog.getByLabel("Email").fill(employee.email);
  await dialog.getByLabel("Hire date").fill(employee.hireDate);
  await dialog.getByLabel("Dependents").fill(String(employee.dependents));
  await dialog.getByLabel("BPJS JKK class").selectOption(employee.jkk);
  await dialog.getByLabel("Bank account").fill("1234567890");
  await dialog.getByRole("button", { name: "Create record" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("heading", { name: employee.name })).toBeVisible();

  await page.getByRole("button", { name: "Edit record" }).click();
  const edit = page.getByRole("dialog", { name: `Edit ${employee.name}` });
  await edit.getByLabel("PTKP status").fill(employee.ptkp);
  await edit.getByRole("button", { name: "Save changes" }).click();
  await expect(edit).toBeHidden();

  await page.getByLabel("Base (Rp)").fill(String(employee.base));
  await page.getByLabel("Fixed (Rp)").fill(String(employee.fixed ?? 0));
  await page.getByLabel("Variable (Rp)").fill("0");
  await page.getByLabel("Effective").fill(`${employee.hireDate.slice(0, 7)}-01`);
  await page.getByRole("button", { name: "Save compensation" }).click();
  await expect(page.getByText(/Rp/).first()).toBeVisible();

  await page.getByLabel("Kind").selectOption("permanent");
  await page.getByLabel("Start", { exact: true }).first().fill(employee.hireDate);
  await page.getByRole("button", { name: "Add contract" }).click();
  await expect(page.getByText("permanent").first()).toBeVisible();
}

async function verifyAndReviewAllTables(page: Page): Promise<void> {
  await openSurface(page, "Pay");
  await expect(page.getByText("7 review(s) required")).toBeVisible();
  await page.getByRole("button", { name: "Load demo shapes" }).click();
  const seedDialog = page.getByRole("dialog", { name: "Load demo rate tables?" });
  await expect(seedDialog).toBeVisible();
  await seedDialog.getByRole("button", { name: "Load demo shapes", exact: true }).click();
  await expect(seedDialog).toBeHidden();
  await page.getByRole("button", { name: "Rate tables" }).click();
  const rates = page.getByRole("dialog", { name: "Statutory rate tables" });
  await expect(rates).toBeVisible();

  // The monthly readiness gate needs seven tables; the engine ALSO
  // fail-closes when a minimum-wage table is present but unverified
  // (blocking `minimum_wage_unusable` anomaly), so verify it here too.
  // Overtime/severance/THR formulas stay unverified on purpose.
  const required = [
    "bpjs kesehatan",
    "bpjs ketenagakerjaan jht",
    "bpjs ketenagakerjaan jp",
    "bpjs jkk",
    "bpjs jkm",
    "pph21 ter",
    "pph21 ptkp",
    "minimum wage",
  ];

  for (const [index, kind] of required.entries()) {
    const row = rates.locator("tr", { hasText: kind });
    await expect(row).toHaveCount(1);
    await row.getByRole("button", { name: "Verify", exact: true }).click();
    await rates.getByLabel("Source note").fill(`E2E source check ${index + 1} — PMK fixture`);
    await rates.getByLabel("Confirm your password").fill(PASSWORD);
    await rates.getByRole("button", { name: "Verify table" }).click();
    await expect(rates.getByText(/Table verified and audited/)).toBeVisible();
    await row.getByRole("button", { name: "Record review", exact: true }).click();
    const modal = page.getByRole("dialog", { name: "Record accountant review" });
    await expect(modal).toBeVisible();
    await modal.getByLabel("Reviewer name").fill("E2E Fixture Reviewer (not production)");
    await modal.getByLabel("Firm").fill("HRAgents fixture desk");
    await modal.getByLabel("Reference").fill(`E2E-FIXTURE-${index + 1}`);
    await modal.getByLabel("Your password").fill(PASSWORD);
    await modal.getByRole("button", { name: "Record review" }).click();
    await expect(modal).toBeHidden();
    await expect(row.getByRole("button", { name: "Record review", exact: true })).toHaveCount(0);
  }

  await rates.getByRole("button", { name: "Close dialog" }).click();
  await expect(page.getByText("7 review(s) required")).toBeHidden();
}

test("packaged app: a real HR day from setup to signed payroll", async () => {
  test.setTimeout(900_000);
  const cdp = process.env.HRAGENTS_CDP_URL ?? "http://127.0.0.1:9223";
  const browser = await chromium.connectOverCDP(cdp);
  const context = browser.contexts()[0];
  const page = context.pages()[0] ?? (await context.newPage());
  await page.waitForLoadState("domcontentloaded");
  page.setDefaultTimeout(20_000);
  const dataDir = process.env.HRAGENTS_E2E_DATA_DIR ?? ".";

  step("first run");
  await page.getByLabel("Company name").fill("Nusantara Kopi Sejahtera");
  await page.getByLabel("Your name").fill("Rina Pratiwi");
  await page.getByLabel("Username").fill("rina");
  await page.getByLabel("Password", { exact: true }).fill(PASSWORD);
  await page.getByLabel("Confirm password").fill(PASSWORD);
  await page.getByRole("button", { name: "Create installation" }).click();

  await page.getByText("Store your recovery key").waitFor();
  await page.getByLabel(/I stored this key offline/).check();
  await page.getByRole("button", { name: "Enter HRAgents" }).click();
  await expect(page.getByRole("heading", { name: "Today" })).toBeVisible();

  // The real update channel may announce a newer signed release during this
  // walkthrough. Snooze the card so it cannot cover controls; production
  // behavior is covered by the live update drill.
  const later = page.getByRole("button", { name: "Not now" });
  for (let attempt = 0; attempt < 20; attempt += 1) {
    if ((await later.count()) > 0 && (await later.first().isVisible())) {
      await later.first().click();
      break;
    }
    await page.waitForTimeout(500);
  }

  step("update panel is wired to the signed channel");
  await openSurface(page, "Settings");
  await expect(page.getByText("Updates", { exact: true })).toBeVisible();
  await expect(page.getByText(/You are running v/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Check for updates" })).toBeVisible();

  step("hire a finance associate through the full offer flow");
  await openSurface(page, "Hire");
  await page.getByRole("button", { name: "New job" }).click();
  const jobDialog = page.getByRole("dialog", { name: "Create a job" });
  await jobDialog.getByLabel("Job title").fill("Finance & Operations Associate");
  await jobDialog.getByLabel("Org unit").fill("Finance");
  await jobDialog.getByRole("button", { name: "Create job" }).click();
  await expect(jobDialog).toBeHidden();
  await expect(page.getByRole("button", { name: "Finance & Operations Associate" })).toBeVisible();

  // FPPK: jobs are created as requisition drafts and must be approved and
  // published by a named human (note + password) before sourcing.
  await page.getByRole("button", { name: "Approve & publish" }).click();
  const approveRequisition = page.getByRole("dialog", { name: "Approve this requisition?" });
  await expect(approveRequisition).toBeVisible();
  await approveRequisition
    .getByLabel("Reason")
    .fill("Kebutuhan tim finance untuk proyek kuartal ini");
  await approveRequisition.getByLabel("Confirm your password").fill(PASSWORD);
  await approveRequisition.getByRole("button", { name: "Approve & publish" }).click();
  await expect(approveRequisition).toBeHidden();

  await page.getByRole("button", { name: "Import CV" }).click();
  const importDialog = page.getByRole("dialog", { name: "Import a candidate" });
  await importDialog.getByLabel("Full name").fill("Ayu Lestari");
  await importDialog.getByLabel("Email").fill("ayu.lestari@example.co.id");
  await importDialog.getByLabel("Headline").fill("Finance and operations generalist");
  await importDialog.getByRole("combobox", { name: "Source", exact: true }).selectOption({ label: "Referral" });
  await importDialog.getByRole("combobox", { name: "Job", exact: true }).selectOption({ label: "Finance & Operations Associate" });
  await importDialog.getByRole("combobox", { name: "Consent", exact: true }).selectOption("granted");
  await importDialog.getByRole("button", { name: /Import and open/ }).click();
  await expect(importDialog).toBeHidden();
  await expect(page.getByRole("heading", { name: "Ayu Lestari" })).toBeVisible();

  step("picture-workflow cards: FAD, DCK, recommendation, psikotes, DAA, D4E");
  await expect(page.getByText("FAD absolute criteria")).toBeVisible();
  await expect(page.getByText("No FAD criteria are configured for this job.")).toBeVisible();
  await expect(page.getByText("Candidate data completeness (DCK)")).toBeVisible();
  await expect(page.getByRole("button", { name: "Auto-fill DCK from CV" })).toBeVisible();
  await expect(page.getByText("Psychological test (psikotes)")).toBeVisible();
  await expect(page.getByText("Final review (D4E)")).toBeVisible();
  await expect(page.getByRole("button", { name: "Add to talent pool" })).toBeVisible();
  await expect(page.getByText("Recommendation", { exact: true })).toBeVisible();

  // DCK completeness: a fresh import is incomplete, so the reminder draft
  // button exists and creates a real draft message listing missing fields.
  await page.getByRole("button", { name: "Draft data-completion message" }).click();
  await expect(page.getByText(/Halo Ayu Lestari, untuk melengkapi data lamaran Anda/)).toBeVisible();

  // DAA: request user-interview approval; the pending approval card appears
  // in the application and can be decided there (note + password).
  await page.getByRole("button", { name: "Request user approval (DAA)" }).click();
  const daaTitle = page.getByText("DAA: wawancara user Ayu Lestari").first();
  await expect(daaTitle).toBeVisible();
  const daaCard = page
    .locator(".card.card-pad", { hasText: "DAA: wawancara user Ayu Lestari" })
    .first();
  await daaCard.getByRole("button", { name: "Approve", exact: true }).click();
  const decideDaa = page.getByRole("dialog", { name: "Approve this request?" });
  await expect(decideDaa).toBeVisible();
  await decideDaa
    .getByLabel("Reason")
    .fill("User menyetujui wawancara kandidat untuk tahap berikutnya");
  await decideDaa.getByLabel("Confirm your password").fill(PASSWORD);
  await decideDaa.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(decideDaa).toBeHidden();
  await expect(page.getByText("DAA: wawancara user Ayu Lestari")).toHaveCount(0);

  // D4E final review: checklist recorded under a fresh password.
  await expect(page.getByText("No final review recorded yet.")).toBeVisible();
  await page.getByLabel("Documents verified").check();
  await page.getByLabel("Evaluation reviewed").check();
  await page.getByLabel("User approved").check();
  await page.getByRole("button", { name: "Record final review" }).click();
  const finalReviewDialog = page.getByRole("dialog", { name: "Final review (D4E)" });
  await expect(finalReviewDialog).toBeVisible();
  await finalReviewDialog.getByLabel("Reason").fill("Dokumen, evaluasi, dan persetujuan user lengkap");
  await finalReviewDialog.getByLabel("Confirm your password").fill(PASSWORD);
  await finalReviewDialog.getByRole("button", { name: "Record final review" }).click();
  await expect(finalReviewDialog).toBeHidden();
  await expect(page.getByText("No final review recorded yet.")).toHaveCount(0);

  await page.getByRole("button", { name: /Extract|Re-extract/ }).click();
  const extract = page.getByRole("dialog", { name: /Extract evidence and score/ });
  await extract.getByLabel("CV or portfolio text").fill(
    "Ayu Lestari — Finance & Operations. Six years running AP/AR for a 120-person distributor. " +
      "Closed monthly books within five working days, reduced overdue receivables by 31%, and led a migration " +
      "from spreadsheets to an accrual ledger. Managed payroll preparation for 120 staff with an external accountant, " +
      "reconciled BPJS and PPh 21, and documented every control. Fluent in Bahasa Indonesia and English.",
  );
  await extract.getByRole("button", { name: "Run extraction" }).click();
  await expect(extract).toBeHidden();
  await expect(page.getByText("Evidence", { exact: true })).toBeVisible();

  const stage = page.getByLabel("Application stage");
  for (const next of ["screening", "review", "interview", "offer"]) {
    await stage.selectOption(next);
    await expect(page.getByLabel("Application stage")).toHaveValue(next);
  }

  await page.getByRole("button", { name: "New offer" }).click();
  const offerDialog = page.getByRole("dialog", { name: /Draft an offer/ });
  await offerDialog.getByLabel("Position").fill("Finance & Operations Associate");
  await offerDialog.getByLabel("Monthly salary (IDR)").fill("8500000");
  await offerDialog.getByLabel("Start date").fill(MONTH_START);
  await offerDialog.getByLabel("Expires on").fill(TODAY);
  await offerDialog.getByRole("button", { name: "Save draft" }).click();
  await expect(offerDialog).toBeHidden();
  await expect(page.getByText("Rp8.500.000,00")).toBeVisible();

  await page.getByRole("button", { name: "Approve", exact: true }).click();
  const approveOffer = page.getByRole("dialog", { name: "Approve this offer?" });
  await approveOffer.getByLabel("Confirm your password").fill(PASSWORD);
  await approveOffer.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(approveOffer).toBeHidden();
  // The letter is generated while the offer is Approved (before sending);
  // signing later hashes exactly this stored letter.
  await page.getByRole("button", { name: "Generate letter" }).click();
  await page.getByRole("button", { name: "Mark sent" }).click();
  const sendOffer = page.getByRole("dialog", { name: "Mark offer as sent" });
  await expect(sendOffer).toBeVisible();
  await sendOffer.getByRole("button", { name: "Mark sent" }).click();
  await expect(sendOffer).toBeHidden();
  await page.getByRole("button", { name: "Sign & accept" }).click();
  const signOffer = page.getByRole("dialog", { name: "Record signed acceptance" });
  await signOffer.getByLabel("Candidate's full legal name").fill("Ayu Lestari");
  await signOffer.getByLabel(/The candidate has read the offer letter/).check();
  await signOffer.getByRole("button", { name: "Record acceptance" }).click();
  await expect(signOffer).toBeHidden();
  await page.getByRole("button", { name: "Create employee record" }).click();
  const createEmployee = page.getByRole("dialog", { name: "Create employee record" });
  await expect(createEmployee).toBeVisible();
  await createEmployee.getByRole("button", { name: "Create employee record" }).click();
  await expect(createEmployee).toBeHidden();
  await expect(page.getByText(/Ayu Lestari/).first()).toBeVisible();

  step("complete the offer-created payroll profile");
  await openSurface(page, "People");
  await page.getByRole("button", { name: /Ayu Lestari/ }).first().click();
  await page.getByRole("button", { name: "Edit record" }).click();
  const ayuProfile = page.getByRole("dialog", { name: "Edit Ayu Lestari" });
  await ayuProfile.getByLabel("PTKP status").fill("TK/0");
  await ayuProfile.getByLabel("JKK risk class").selectOption("1");
  await ayuProfile.getByLabel("Bank account").fill("1234567890");
  await ayuProfile.getByRole("button", { name: "Save changes" }).click();
  await expect(ayuProfile).toBeHidden();

  step("build the rest of the team");
  await addEmployee(page, {
    no: "E-1002",
    name: "Budi Santoso",
    title: "Senior Barista",
    unit: "Operations",
    email: "budi.santoso@example.co.id",
    hireDate: LAST_YEAR,
    ptkp: "K/1",
    dependents: 1,
    jkk: "2",
    base: 5200000,
    fixed: 400000,
  });
  await addEmployee(page, {
    no: "E-1003",
    name: "Citra Dewi",
    title: "HR & Admin Intern",
    unit: "People",
    email: "citra.dewi@example.co.id",
    hireDate: MONTH_START,
    ptkp: "TK/0",
    dependents: 0,
    jkk: "1",
    base: 3000000,
  });

  step("onboarding for the new intern");
  await page.getByRole("tab", { name: "Onboarding", exact: true }).click();
  await page.getByRole("button", { name: "Start onboarding" }).click();
  await expect(page.getByText(/steps complete/)).toBeVisible();
  await page.getByRole("button", { name: /^Mark .* complete$/ }).first().click();
  await expect(page.getByText(/steps complete/)).toBeVisible();

  step("leave request and approval");
  await page.getByRole("tab", { name: "Leave", exact: true }).click();
  await page.getByLabel("New leave type name").fill("Cuti tahunan");
  await page.getByLabel("Annual days").fill("12");
  await page.getByRole("button", { name: "Add type" }).click();
  await expect(page.getByText(/Cuti tahunan/).first()).toBeVisible();
  await page.getByRole("combobox", { name: /^Leave type/ }).selectOption({ label: "Cuti tahunan" });
  await page.getByLabel("Entitlement days", { exact: true }).fill("12");
  await page.getByRole("button", { name: "Set entitlement" }).click();
  await page.getByRole("spinbutton", { name: /^Days/ }).fill("1");
  await page.getByLabel("Reason").fill("Family wedding in Surabaya");
  await page.getByRole("button", { name: "Record request" }).click();
  const requestRow = page.locator(".list-row", { hasText: "Family wedding in Surabaya" }).first();
  await requestRow.getByRole("button", { name: "Approve" }).click();
  const leaveApprove = page.getByRole("dialog", { name: "Approve leave" });
  await expect(leaveApprove).toBeVisible();
  await leaveApprove.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(leaveApprove).toBeHidden();
  await expect(page.getByText("approved").first()).toBeVisible();

  step("attendance and overtime evidence");
  await openSurface(page, "Attendance");
  await page.getByLabel("Name", { exact: true }).fill("Pagi");
  await page.getByLabel("Start", { exact: true }).first().fill("08:00");
  await page.getByLabel("End", { exact: true }).first().fill("17:00");
  await page.getByRole("button", { name: "Add shift" }).click();
  await expect(page.getByText(/Pagi/).first()).toBeVisible();
  // Two EmployeePickers exist now (check-in form + portal PIN card): scope
  // the check-in one to its own form.
  const checkinForm = page.locator("form").filter({ hasText: "Save check-in" }).first();
  await checkinForm.getByLabel(/Type at least 2 letters/).fill("Ayu");
  await page.getByRole("option", { name: /Ayu Lestari/ }).click();
  await expect(page.getByRole("button", { name: "Save check-in" })).toBeEnabled();
  await page.getByLabel("In", { exact: true }).fill("08:05");
  await page.getByLabel("Out", { exact: true }).fill("18:15");
  await page.getByRole("button", { name: "Save check-in" }).click();
  await expect(page.getByText(/Workdays/)).toBeVisible();

  step("attendance portal: geofence, PIN, employee punch, HR review");
  const portalSection = page
    .locator("section.card", { hasText: "Employee attendance portal (geofence)" })
    .first();
  await expect(portalSection).toBeVisible();
  await portalSection.getByLabel("Enable attendance portal").check();
  await page.getByRole("button", { name: "Add location" }).click();
  await page.getByLabel("Location name 1").fill("Kantor Pusat");
  await page.getByLabel("Latitude 1").fill("-6.175392");
  await page.getByLabel("Longitude 1").fill("106.827153");
  await page.getByLabel("Radius (m) 1").fill("150");
  await page.getByRole("button", { name: "Save portal settings" }).click();
  await expect(page.getByText("Running on port 17890")).toBeVisible();
  // Issue a known PIN for the intern (E-1003) and confirm the one-time panel.
  await portalSection.getByLabel(/Type at least 2 letters/).fill("Citra");
  await page.getByRole("option", { name: /Citra Dewi/ }).click();
  await portalSection
    .getByLabel("Custom PIN (4-8 digits, optional)")
    .fill("246810");
  await page.getByRole("button", { name: "Issue PIN" }).click();
  await expect(
    portalSection.getByText("PIN for Citra Dewi (E-1003): 246810"),
  ).toBeVisible();

  // The employee portal is a real HTTPS server (self-signed install cert):
  // log in, try a punch outside the geofence (refused), then check in/out
  // inside the office radius. Test-only client tolerates the self-signed cert.
  function portalFetch(
    path: string,
    init: { method?: string; headers?: Record<string, string>; body?: string } = {},
  ): Promise<{ status: number; json: () => Promise<unknown> }> {
    return new Promise((resolve, reject) => {
      const req = https.request(
        `https://127.0.0.1:17890${path}`,
        {
          method: init.method ?? "GET",
          headers: {
            ...init.headers,
            // The portal's TLS parser reads Content-Length bodies (no
            // chunked decoding), matching what browsers send for fetch.
            ...(init.body ? { "Content-Length": String(Buffer.byteLength(init.body)) } : {}),
          },
          rejectUnauthorized: false,
        },
        (res) => {
          const chunks: Buffer[] = [];
          res.on("data", (chunk) => chunks.push(chunk as Buffer));
          res.on("end", () =>
            resolve({
              status: res.statusCode ?? 0,
              json: async () => JSON.parse(Buffer.concat(chunks).toString("utf8")),
            }),
          );
        },
      );
      req.on("error", reject);
      if (init.body) req.write(init.body);
      req.end();
    });
  }
  const portalLoginResponse = await portalFetch("/api/login", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ employee_no: "E-1003", pin: "246810" }),
  });
  expect(portalLoginResponse.status).toBe(200);
  const portalLogin = (await portalLoginResponse.json()) as {
    token: string;
    employee: { full_name: string };
  };
  expect(portalLogin.employee.full_name).toBe("Citra Dewi");
  const portalAuth = {
    "Content-Type": "application/json",
    Authorization: `Bearer ${portalLogin.token}`,
  };
  const portalMe = await portalFetch("/api/me", { headers: portalAuth });
  expect(portalMe.status).toBe(200);
  const outsidePunch = await portalFetch("/api/punch", {
    method: "POST",
    headers: portalAuth,
    body: JSON.stringify({ kind: "in", latitude: -6.3, longitude: 106.827153 }),
  });
  expect(outsidePunch.status).toBe(422);
  expect(((await outsidePunch.json()) as { code: string }).code).toBe(
    "E_OUTSIDE_GEOFENCE",
  );
  const insidePunchIn = await portalFetch("/api/punch", {
    method: "POST",
    headers: portalAuth,
    body: JSON.stringify({
      kind: "in",
      latitude: -6.1755,
      longitude: 106.8272,
      accuracy_m: 8,
    }),
  });
  expect(insidePunchIn.status).toBe(201);
  const insidePunchOut = await portalFetch("/api/punch", {
    method: "POST",
    headers: portalAuth,
    body: JSON.stringify({
      kind: "out",
      latitude: -6.1755,
      longitude: 106.8272,
      accuracy_m: 8,
    }),
  });
  expect(insidePunchOut.status).toBe(201);

  // HR review inbox: approve the check-in, reject the check-out.
  await page.getByLabel("Status filter").selectOption("all");
  // Inner punch cards are div.card.card-pad (the outer section is a
  // section.card.card-pad and also contains the employee's name).
  const portalInCard = page
    .locator("div.card.card-pad", { hasText: "Citra Dewi" })
    .filter({ hasText: "Check-in" })
    .first();
  await expect(portalInCard).toBeVisible();
  await portalInCard.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(portalInCard.getByText("approved", { exact: true })).toBeVisible();
  const portalOutCard = page
    .locator("div.card.card-pad", { hasText: "Citra Dewi" })
    .filter({ hasText: "Check-out" })
    .first();
  await portalOutCard.getByRole("button", { name: "Reject", exact: true }).click();
  const rejectPunch = page.getByRole("dialog", { name: "Reject portal punch" });
  await expect(rejectPunch).toBeVisible();
  await rejectPunch
    .getByLabel("Rejection reason")
    .fill("Check-out ganda di menit yang sama; cukup satu catatan");
  await rejectPunch.getByRole("button", { name: "Reject", exact: true }).click();
  await expect(rejectPunch).toBeHidden();
  await expect(portalOutCard.getByText("rejected", { exact: true })).toBeVisible();

  step("complaints: employee files via portal, HR replies and resolves");
  const complaintCreate = await portalFetch("/api/complaints", {
    method: "POST",
    headers: portalAuth,
    body: JSON.stringify({
      category: "attendance",
      title: "Lembur belum tercatat",
      body: "Lembur tanggal kemarin belum tercatat di rekap absensi.",
      anonymous: false,
    }),
  });
  expect(complaintCreate.status).toBe(201);
  const complaintId = ((await complaintCreate.json()) as { complaint: { id: string } })
    .complaint.id;
  await page
    .getByRole("navigation", { name: "Primary" })
    .getByRole("button", { name: /Complaints/ })
    .click();
  await expect(
    page.getByRole("heading", { name: "Complaints", exact: true, level: 1 }),
  ).toBeVisible();
  const complaintRow = page
    .locator("button.list-row", { hasText: "Lembur belum tercatat" })
    .first();
  await expect(complaintRow).toBeVisible();
  await complaintRow.click();
  await expect(page.getByText("Citra Dewi (E-1003)").first()).toBeVisible();
  await page
    .getByLabel("Reply")
    .fill("Kami cek ke atasan langsung; rekap akan dikoreksi minggu ini.");
  await page.getByLabel("Change status (optional)").selectOption("resolved");
  await page.getByRole("button", { name: "Send reply" }).click();
  await expect(complaintRow.getByText("Resolved", { exact: true })).toBeVisible();
  // The employee sees the HR reply and the resolved status on their portal.
  const portalComplaintResponse = await portalFetch(
    `/api/complaints/${complaintId}`,
    { headers: portalAuth },
  );
  expect(portalComplaintResponse.status).toBe(200);
  const portalComplaint = (await portalComplaintResponse.json()) as {
    complaint: { status: string };
    messages: Array<{ author: string; body: string }>;
  };
  expect(portalComplaint.complaint.status).toBe("resolved");
  expect(portalComplaint.messages.length).toBe(1);
  expect(portalComplaint.messages[0].author).toBe("hr");
  expect(portalComplaint.messages[0].body).toContain("rekap akan dikoreksi");

  step("statutory tables: verify and record named reviews");
  await verifyAndReviewAllTables(page);

  step("company payroll preview, sign-off, and export");
  await openSurface(page, "Pay");
  await page.getByRole("button", { name: "Review & run" }).click();
  const preview = page.getByRole("dialog", { name: "Review payroll inputs" });
  await expect(preview).toBeVisible();
  await expect(preview.getByRole("button", { name: "Compute confirmed run" })).toBeEnabled();
  await preview.getByRole("button", { name: "Compute confirmed run" }).click();
  await expect(preview).toBeHidden();
  // Scope to the run row: "computed" also exists as a hidden filter option.
  await expect(
    page.getByRole("button", { name: /employee\(s\) · net .*computed/ }).first(),
  ).toBeVisible();
  // The verified (demo) minimum wage exceeds the intern's wage, so the
  // engine records a blocking `below_minimum_wage` anomaly. A named human
  // records the exception (reason + reauth) before sign-off.
  const wageAnomalyRow = page.locator("div.row", { hasText: "below_minimum_wage" }).first();
  await expect(wageAnomalyRow).toBeVisible();
  await wageAnomalyRow.getByRole("button", { name: "Resolve", exact: true }).click();
  const resolveAnomaly = page.getByRole("dialog", { name: "Resolve blocking anomaly" });
  await expect(resolveAnomaly).toBeVisible();
  await resolveAnomaly
    .getByLabel("Reason")
    .fill("Upah magang di bawah demo UMK; koreksi dijalankan terpisah dengan persetujuan HR");
  await resolveAnomaly.getByLabel("Confirm your password").fill(PASSWORD);
  await resolveAnomaly.getByRole("button", { name: "Record exception" }).click();
  await expect(resolveAnomaly).toBeHidden();
  await expect(page.getByText("below_minimum_wage")).toHaveCount(0);
  await page.getByRole("button", { name: "Sign off payroll" }).click();
  const approvePayroll = page.getByRole("dialog", { name: "Sign off this payroll run" });
  await approvePayroll.getByLabel("Confirm your password").fill(PASSWORD);
  await approvePayroll.getByRole("button", { name: "Approve and freeze" }).click();
  await expect(approvePayroll).toBeHidden();
  await expect(
    page.getByRole("button", { name: /employee\(s\) · net .*approved/ }).first(),
  ).toBeVisible();

  await page.getByRole("button", { name: "Export review packet" }).click();
  const exportDialog = page.getByRole("dialog", { name: "Export the payroll review packet" });
  await exportDialog.getByLabel("Destination path").fill(`${dataDir}/payroll-review.xlsx`);
  await exportDialog.getByRole("button", { name: "Write XLSX" }).click();
  await expect(exportDialog.getByText(/Wrote/)).toBeVisible();
  await exportDialog.getByRole("button", { name: "Close", exact: true }).click();

  await page.getByRole("button", { name: /View/ }).first().click();
  const payslip = page.getByRole("dialog", { name: "Payslip" });
  await expect(payslip).toBeVisible();
  await expect(payslip.getByText(/Take-home pay/)).toBeVisible();
  await payslip.getByRole("button", { name: "Close dialog" }).click();

  step("reports and Ask HR");
  await openSurface(page, "Reports");
  await expect(page.getByRole("heading", { name: /^Headcount \(/ })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Payroll cost" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Hiring funnel" })).toBeVisible();

  // The Ask surface has no page heading by design (chat-first layout);
  // navigate by the rail button and assert the composer is present.
  await page.getByRole("button", { name: "Ask", exact: true }).click();
  await expect(page.getByLabel("Ask a policy question")).toBeVisible();
  await page.getByLabel("Ask a policy question").fill("Berapa hari cuti tahunan?");
  await page.locator("main").getByRole("button", { name: "Ask", exact: true }).click();
  // A fresh packaged install has no provider configured and this run must
  // not spend a real LLM call, so Ask fails closed with Settings guidance
  // A policy library card is no longer part of the Ask surface.
  await expect(page.getByRole("button", { name: "Open Settings → Provider" })).toBeVisible();

  step("email (Resend) settings save with reauth");
  await openSurface(page, "Settings");
  await page.getByRole("tab", { name: "Email (Resend)", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Email delivery (Resend)" })).toBeVisible();
  await expect(page.getByText("API key not set")).toBeVisible();
  await page.getByLabel("Sender name").fill("Nusantara Kopi HR");
  await page.getByLabel("Sender email").fill("hr@nusantarakopi.example");
  await page.getByLabel("Confirm password").fill(PASSWORD);
  await page.getByRole("button", { name: "Save email settings" }).click();
  await expect(page.getByText("Email settings saved.")).toBeVisible();

  step("backup, audit chain, and retention disclosure");
  await page.getByRole("tab", { name: "Backup, audit & compliance", exact: true }).click();
  await page.getByLabel("Backup path").fill(`${dataDir}/hr-backup.hrbackup`);
  await page.getByRole("button", { name: "Create encrypted backup set" }).click();
  await expect(page.getByText(/Encrypted backup set written/)).toBeVisible();
  await page.getByRole("button", { name: "Verify chain" }).click();
  await expect(page.getByText(/Verified \d+ entries/)).toBeVisible();

  await page.getByRole("button", { name: "Seed default policies" }).click();
  await expect(page.getByText(/\d+ active policies/)).toBeVisible();

  step("language switch and lock/unlock");
  await page.getByRole("tab", { name: "General", exact: true }).click();
  await page.getByLabel("Language").selectOption("id");
  await expect(page.getByRole("button", { name: /Gaji/ })).toBeVisible();
  await page.getByLabel("Bahasa").selectOption("en");
  await expect(page.getByRole("button", { name: "Pay" })).toBeVisible();

  await page.getByRole("button", { name: "Lock" }).click();
  await expect(page.getByText("HRAgents is locked")).toBeVisible();
  await page.locator('input[type="password"]:visible').fill(PASSWORD);
  await page.getByRole("button", { name: "Unlock" }).click();
  await expect(page.getByRole("navigation", { name: "Primary" })).toBeVisible();

  await browser.close();
});
