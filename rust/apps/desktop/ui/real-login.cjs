const { chromium } = require('playwright');
const sleep = (ms) => new Promise(r => setTimeout(r, ms));
(async () => {
  const browser = await chromium.connectOverCDP('http://127.0.0.1:9229');
  const page = browser.contexts()[0].pages().find(p => p.url().includes('tauri.localhost'));
  await page.waitForLoadState('domcontentloaded');
  for (let i = 0; i < 30; i++) { if (await page.evaluate(() => Boolean(window.__TAURI_INTERNALS__))) break; await sleep(500); }
  const info = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('app_info'));
  console.log('APPINFO', JSON.stringify(info));
  const theme = await page.evaluate(() => ({ theme: localStorage.getItem('hragents.theme'), html: document.documentElement.getAttribute('data-theme') }));
  console.log('THEME', JSON.stringify(theme));
  await page.waitForTimeout(800);
  const panel = await page.locator('.login-brand');
  if (await panel.count()) {
    const colors = await page.evaluate(() => {
      const p = document.querySelector('.login-brand');
      const h = document.querySelector('.login-brand h2');
      const body = document.querySelector('.login-brand p');
      const s = getComputedStyle(p);
      return { panel: s.backgroundColor, body: body ? getComputedStyle(body).color : null, heading: h ? getComputedStyle(h).color : null };
    });
    console.log('COLORS', JSON.stringify(colors));
    await page.screenshot({ path: 'D:/hragents-shots/real-login.png' });
    console.log('shot saved');
  } else {
    await page.screenshot({ path: 'D:/hragents-shots/real-state.png' });
    console.log('not on login screen; shot saved');
  }
  await browser.close();
})();
