const { chromium } = require('playwright');
const sleep = (ms) => new Promise(r => setTimeout(r, ms));
(async () => {
  const browser = await chromium.connectOverCDP('http://127.0.0.1:9229');
  const page = browser.contexts()[0].pages().find(p => p.url().includes('tauri.localhost'));
  for (let i = 0; i < 20; i++) { try { if (await page.evaluate(() => Boolean(window.__TAURI_INTERNALS__))) break; } catch {} await sleep(500); }
  let installButton = null;
  for (let i = 0; i < 60; i++) {
    const candidates = page.getByRole('button', { name: /install|restart|update/i });
    if (await candidates.count().catch(() => 0) > 0) { installButton = candidates.last(); break; }
    await sleep(3000);
  }
  if (!installButton) { console.log('NO_INSTALL_BUTTON'); await browser.close(); return; }
  await installButton.click().catch(() => {});
  await browser.close().catch(() => {});
  await sleep(25000);
  for (let attempt = 0; attempt < 40; attempt++) {
    try {
      const next = await chromium.connectOverCDP('http://127.0.0.1:9229');
      const p = next.contexts()[0].pages().find(pg => pg.url().includes('tauri.localhost'));
      const version = await p.evaluate(() => window.__TAURI_INTERNALS__.invoke('app_info')).then((i) => i.version).catch(() => null);
      if (version && version === '0.1.32') {
        console.log('VERSION_AFTER', version);
        // Searchable picker end-to-end.
        await p.locator('.nav-item', { hasText: 'Attendance' }).click();
        await p.waitForTimeout(1500);
        const picker = p.getByPlaceholder(/Type at least 2 letters/i);
        await picker.fill('Sari');
        await p.waitForTimeout(1500);
        const options = await p.locator('[role="option"]').allInnerTexts();
        console.log('PICKER_OPTIONS', options.join(' | ').slice(0, 160));
        await p.locator('[role="option"]').first().click();
        await p.waitForTimeout(2500);
        const register = await p.locator('.card', { hasText: 'Month register' }).innerText().catch(() => '');
        console.log('REGISTER', register.replace(/\n/g, ' | ').slice(0, 260));
        await p.screenshot({ path: 'D:/hragents-shots/v32-attendance-register.png' });
        // Edit check-in dialog opens (read-only inspection; cancel).
        const edit = p.getByRole('button', { name: 'Edit check-in' }).first();
        if (await edit.count()) { await edit.click(); await p.waitForTimeout(1000); console.log('EDIT_DIALOG', await p.getByRole('dialog').innerText().then((t) => t.replace(/\n/g, ' ').slice(0, 120)).catch(() => 'none')); await p.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click(); }
        await next.browser.close();
        return;
      }
      await next.browser.close();
    } catch {}
    await sleep(5000);
  }
  console.log('UPDATE_NOT_CONFIRMED');
})();
