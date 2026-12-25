// SPDX-License-Identifier: GPL-3.0-or-later
// Drives the real app (window, tray process, pipe, supervisor, sing-box) against a local
// Shadowsocks server. No TUN adapter, no administrator rights. Needs the cores and internet.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { chromium } from 'playwright-core';

const root = path.resolve(import.meta.dirname, '..');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tunvia-e2e-'));
const appExe = path.join(root, 'target/debug/tunvia.exe');
const appData = path.join(process.env.APPDATA, 'app.tunvia.desktop');
if (fs.existsSync(appData)) throw new Error(`${appData} exists. Move it away first, so real servers are not touched.`);
const cargo = (args) => execFileSync('cargo', args, { cwd: root, stdio: 'inherit' });
cargo(['build', '-p', 'tunvia-service', '--example', 'dev_service']);
cargo(['build', '-p', 'tunvia', '--features', 'dev-service,tauri/custom-protocol']);

const core = path.join(dir, 'core');
fs.mkdirSync(path.join(core, 'rules'), { recursive: true });
fs.mkdirSync(path.join(dir, 'data'));
fs.mkdirSync(path.join(dir, 'server'));
for (const c of ['sing-box', 'xray']) fs.copyFileSync(path.join(root, `src-tauri/binaries/${c}-x86_64-pc-windows-msvc.exe`), path.join(core, `${c}.exe`));
for (const f of fs.readdirSync(path.join(root, 'resources/rules'))) fs.copyFileSync(path.join(root, 'resources/rules', f), path.join(core, 'rules', f));

const freePort = () => new Promise((ok) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => ok(port)); }); });
const [ssPort, cdp] = [await freePort(), await freePort()];
fs.writeFileSync(path.join(dir, 'server/s.json'), JSON.stringify({
  log: { level: 'error' },
  inbounds: [{ type: 'shadowsocks', listen: '127.0.0.1', listen_port: ssPort, method: 'aes-128-gcm', password: 'secret' }],
  outbounds: [{ type: 'direct' }],
}));
const children = [];
const start = (exe, args, env = {}) => {
  const c = spawn(exe, args, { cwd: dir, stdio: 'ignore', env: { ...process.env, ...env } });
  children.push(c);
  return c;
};
start(path.join(root, 'src-tauri/binaries/sing-box-x86_64-pc-windows-msvc.exe'), ['run', '-c', 'server/s.json']);
const results = [];
const check = (name, ok) => { results.push(ok); console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}`); };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let browser;
try {
  const appEnv = { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdp}` };
  const app = start(appExe, [], appEnv);
  for (let i = 0; !browser && i < 40; i++) {
    await wait(500);
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdp}`).catch(() => undefined);
  }
  const page = browser.contexts()[0].pages()[0];
  const errors = [];
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  page.on('pageerror', (e) => errors.push(String(e)));
  const has = (text, ms = 15000) => page.getByText(text, { exact: false }).first().waitFor({ timeout: ms }).then(() => true, () => false);
  check('without the helper, the app says so', await has("Tunvia's helper isn't running."));
  const service = start(path.join(root, 'target/debug/examples/dev_service.exe'), [core, path.join(dir, 'data'), appExe]);
  check('finds the helper when it starts', await has('Add a server to get started'));

  const link = `ss://${Buffer.from('aes-128-gcm:secret').toString('base64url')}@127.0.0.1:${ssPort}#Local%20test`;
  start(appExe, [`tunvia://import/${encodeURIComponent(link)}`], appEnv);
  check('a tunvia:// link asks first and names the host', await has('Add servers from 127.0.0.1?'));
  check('nothing is added before the answer', await page.locator('.power').count() === 0);
  await page.locator('dialog .btn-primary').click();
  check('adds the server', await has('Added 1 server.'));
  await page.locator('.power').click();
  check('connects', await has('Connected', 30000) && (await page.locator('.power').getAttribute('data-state')) === 'on');
  check('shows the server in use', await has('Local test'));
  await page.screenshot({ path: path.join(root, 'screenshots/real-connected.png') });

  await page.locator('section').last().locator('button').first().click();
  check('measures the server', await page.locator('[data-row="2"]').getByText(/\d+ ms/).waitFor({ timeout: 15000 }).then(() => true, () => false));
  await page.locator('[data-row="2"] + div button').click();
  await page.getByRole('menuitem').first().click();
  check('Shadowsocks offers no SNI or host', await page.locator('input').count() === 0);
  await page.locator('button[aria-expanded]').click();
  await page.locator('input').fill('https://127.0.0.1/x');
  await page.locator('.btn-primary').click();
  check('suggests the host inside a pasted address', await has('Use 127.0.0.1'));
  await page.getByText('Use 127.0.0.1').click();
  await page.locator('.btn').first().click();
  check('the Test button works', await has(/Works · \d+ ms/, 30000));
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');

  // The window's own rights: no network and no other commands.
  const blocked = await page.evaluate(() => fetch('https://example.com').then(() => false, () => true));
  check('the window cannot reach the network', blocked);
  const denied = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('plugin:dialog|open', { options: {} }).then(() => false, () => true));
  check('the window cannot call other plugins', denied);
  errors.length = 0; // those two cause errors on purpose

  service.kill();
  check('a stopped helper is noticed', await has("Tunvia's helper isn't running.", 20000));
  await wait(500);
  const cores = execFileSync('powershell', ['-NoProfile', '-Command', `@(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like '${core}\\*' }).Count`]).toString().trim();
  check('ending the helper also ends the core', cores === '0');
  start(path.join(root, 'target/debug/examples/dev_service.exe'), [core, path.join(dir, 'data'), appExe]);
  check('recovers when the helper returns', await has('Not connected', 20000));
  check('no errors in the window', errors.length === 0);
  if (errors.length) console.log(errors);
  const saved = fs.readFileSync(path.join(appData, 'data.bin'));
  check('saved data is encrypted', !saved.includes('secret') && !saved.includes('127.0.0.1'));
  app.kill();
} catch (e) {
  check(`no unexpected error (${e.message.split('\n')[0]})`, false);
} finally {
  await browser?.close().catch(() => {});
  for (const c of children) c.kill();
  await wait(1500);
  for (const d of [dir, appData]) fs.rmSync(d, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
process.exit(results.every(Boolean) ? 0 : 1);
