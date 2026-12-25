// SPDX-License-Identifier: GPL-3.0-or-later
// Takes a picture of every state in light and dark, English and Sinhala, at 100% and 200%,
// and at the smallest window size. Fails when text is cut off. Needs Microsoft Edge.
import fs from 'node:fs';
import { chromium } from 'playwright-core';
process.env.TUNVIA_FAKE = '1';
const { createServer } = await import('vite');

const STATES = ['empty', 'off', 'starting', 'checking', 'on', 'NoInternet', 'ServerUnreachable', 'SubscriptionExpired',
  'ClockWrong', 'SharingConflict', 'OtherVpn', 'TunnelNotCarryingTraffic', 'CoreBlocked', 'ServiceMissing', 'CoreCrashed', 'PortInUse'];
const out = 'screenshots';
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out);
const server = await createServer({ server: { port: 1421 }, logLevel: 'error' });
await server.listen();
const browser = await chromium.launch({ channel: 'msedge' });
const problems = [];
let count = 0;

/** Text that is cut off, or anything wider than the window. */
const cutOff = () => {
  const bad = [];
  if (document.documentElement.scrollWidth > innerWidth) bad.push('page is too wide');
  for (const el of document.querySelectorAll('#root *')) {
    const s = getComputedStyle(el);
    const own = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
    if (!own || el.closest('.sr-only') || s.textOverflow === 'ellipsis' || el.tagName === 'OPTION') continue;
    const r = el.getBoundingClientRect();
    if (r.width === 0) continue;
    if (el.scrollWidth > el.clientWidth + 1 && s.display !== 'inline') bad.push(`cut: ${el.textContent}`);
    if (r.left < -1 || r.right > innerWidth + 1) bad.push(`outside: ${el.textContent}`);
  }
  for (const m of document.querySelectorAll('[role=menu], dialog[open]')) {
    const r = m.getBoundingClientRect();
    if (r.top < 0 || r.left < 0 || r.bottom > innerHeight || r.right > innerWidth) bad.push('menu or dialog leaves the window');
  }
  return bad;
};
const smallTargets = () => [...document.querySelectorAll('button, input, select')]
  .filter((b) => b.getBoundingClientRect().height > 0 && b.getBoundingClientRect().height < 39.5)
  .map((b) => `small target: ${b.getAttribute('aria-label') ?? b.textContent}`);

async function shot(page, name) {
  await page.waitForTimeout(80);
  for (const p of [...(await page.evaluate(cutOff)), ...(await page.evaluate(smallTargets))]) problems.push(`${name}: ${p}`);
  await page.screenshot({ path: `${out}/${name}.png` });
  count++;
}

for (const lang of ['en', 'si']) for (const theme of ['light', 'dark'])
  for (const [size, w, h, scale] of [['100', 400, 640, 1], ['200', 400, 640, 2], ['min', 360, 560, 1]]) {
    const context = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: scale, reducedMotion: 'reduce' });
    const page = await context.newPage();
    page.on('pageerror', (e) => problems.push(`${lang}-${theme}: ${e}`));
    page.on('console', (m) => { if (m.type() === 'error') problems.push(`${lang}-${theme}: ${m.text()}`); });
    const at = `${lang}-${theme}-${size}`;
    const open = async (query) => {
      await page.goto(`http://127.0.0.1:1421/?lang=${lang}&theme=${theme}&${query}`);
      await page.waitForSelector('h1');
    };
    for (const state of STATES) {
      await open(`state=${state}`);
      await shot(page, `${at}-home-${state}`);
    }
    for (const mode of ['proxy', 'system_proxy']) {
      await open(`state=on&mode=${mode}`);
      await shot(page, `${at}-home-${mode}`);
    }
    for (const mode of ['vpn', 'proxy']) {
      await open(`state=on&mode=${mode}`);
      await page.locator('.mode-tab > button').click();
      await shot(page, `${at}-home-mode-open-${mode}`);
    }
    await open('state=on&rules=1');
    await shot(page, `${at}-home-rules`);
    await open('state=on&nowhere=1');
    await shot(page, `${at}-home-no-country`);
    for (const [name, query] of [['', 'mode=system_proxy'], ['-rules', 'rules=1']]) {
      await open(`state=off&${query}`);
      await page.locator('header button').click();
      await page.locator('section').nth(1).locator('.btn').last().click();
      await shot(page, `${at}-advanced${name}`);
      await page.locator('form input').first().fill('nonsense');
      await page.locator('form .btn').first().click();
      await page.locator('main > div').evaluate((e) => e.scrollTo(0, e.scrollHeight));
      await shot(page, `${at}-advanced${name}-end`);
    }
    for (const kind of ['', '&reality=1']) {
      await open(`state=on${kind}`);
      await page.locator('section').last().locator('button').first().click();
      await page.locator('[data-row="3"] + div button').click();
      await page.getByRole('menuitem').first().click();
      await page.locator('form input').nth(3).fill('nonsense');
      await page.locator('.btn-primary').click();
      await shot(page, `${at}-edit${kind ? '-reality' : ''}`);
      await page.locator('form > div').first().evaluate((e) => e.scrollTo(0, e.scrollHeight));
      await shot(page, `${at}-edit${kind ? '-reality' : ''}-end`);
    }
    await page.keyboard.press('Escape');
    await page.locator('h2 ~ div button').first().click();
    await page.getByRole('menuitem').first().click();
    await page.locator('dialog input').nth(1).fill('nonsense');
    await page.locator('dialog .btn-primary').click();
    await shot(page, `${at}-edit-subscription`);
    await open('state=on&reality=1&trust=1');
    await page.locator('section button').first().waitFor();
    await page.locator('section').last().locator('button').first().click();
    await shot(page, `${at}-servers`);
    await page.locator('header button[aria-haspopup]').click();
    await shot(page, `${at}-servers-add`);
    await page.keyboard.press('Escape');
    await page.locator('[data-row="3"]').focus();
    await page.locator('[data-row="3"] + div button').click();
    await shot(page, `${at}-servers-menu`);
    await page.locator('[role=menuitem]').nth(1).click();
    await page.locator('input').first().fill('https://example.com/x');
    await page.locator('.btn-primary').click();
    await shot(page, `${at}-host-suggest`);
    await page.locator('input').first().fill('custom.example.net');
    await page.locator('button[aria-expanded]').click();
    await page.locator('.btn').first().click();
    await page.waitForTimeout(400);
    await shot(page, `${at}-host-tested`);
    await page.locator('.btn-primary').click();
    await shot(page, `${at}-host-trust`);
    await open('state=off');
    await page.locator('header button').click();
    await shot(page, `${at}-settings`);
    await page.locator('main > div').evaluate((e) => e.scrollTo(0, e.scrollHeight));
    await shot(page, `${at}-settings-end`);
    await context.close();
  }

// Keyboard only: open Servers, choose with the arrows, go back, connect.
{
  const page = await (await browser.newContext({ viewport: { width: 400, height: 640 } })).newPage();
  await page.goto('http://127.0.0.1:1421/?state=off&servers=1000');
  await page.waitForSelector('.power');
  const press = async (...keys) => { for (const k of keys) { await page.keyboard.press(k); await page.waitForTimeout(60); } };
  await press('Tab', 'Tab', 'Tab', 'Tab', 'Enter');
  await page.waitForSelector('[data-row="0"]');
  if (await page.locator('[role=radio]').count() > 60) problems.push('the long list is not virtual');
  await press('Tab', 'Tab', 'Tab', 'ArrowDown', 'ArrowDown', 'Enter');
  if ((await page.locator('[data-row="3"]').getAttribute('aria-checked')) !== 'true') problems.push('keyboard: cannot choose a server');
  await press('End');
  await page.waitForTimeout(200);
  if (!(await page.evaluate(() => document.activeElement?.textContent?.includes('1000')))) problems.push('keyboard: End does not reach the last server');
  await press('Escape', 'Enter');
  await page.waitForTimeout(1800);
  if ((await page.locator('.power').getAttribute('data-state')) !== 'on') problems.push('keyboard: cannot connect');
}
await browser.close();
await server.close();
console.log(`${count} screenshots, ${problems.length} problems`);
for (const p of [...new Set(problems)].slice(0, 60)) console.log(p);
process.exit(problems.length ? 1 : 0);
