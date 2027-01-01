// Row 3050: drives the installed Chrome, headless, with a throwaway profile. No
// name resolves but 127.0.0.1, and every request elsewhere is failed and listed.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

export async function browser() {
  const profile = mkdtempSync(join(tmpdir(), 'row3050-chrome-'));
  const child = spawn(CHROME, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--no-first-run',
    '--disable-background-networking', '--disable-component-update', '--disable-sync', '--no-default-browser-check',
    '--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1', '--window-size=1100,900', 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
  const endpoint = await new Promise((done, fail) => {
    let said = '';
    child.stderr.on('data', (d) => {
      said += d;
      const found = said.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (found) done(found[1]);
    });
    setTimeout(() => fail(new Error('Chrome did not start')), 60000);
  });
  const pages = await (await fetch(`http://127.0.0.1:${endpoint}/json/list`)).json();
  const socket = new WebSocket(pages.find((p) => p.type === 'page').webSocketDebuggerUrl);
  await new Promise((done) => (socket.onopen = done));
  let id = 0;
  const waiting = new Map();
  const log = { errors: [], requests: [], blocked: [], console: [], sent: [] };
  const send = (method, params = {}) => new Promise((done) => {
    waiting.set(++id, done);
    socket.send(JSON.stringify({ id, method, params }));
  });
  socket.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.id) return waiting.get(m.id)?.(m.result ?? m.error);
    const p = m.params;
    if (m.method === 'Runtime.consoleAPICalled') {
      const text = p.args.map((a) => a.value ?? a.description ?? '').join(' ');
      (p.type === 'error' ? log.errors : log.console).push(text.slice(0, 300));
    }
    if (m.method === 'Runtime.exceptionThrown') log.errors.push(String(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text).slice(0, 300));
    if (m.method === 'Log.entryAdded' && p.entry.level === 'error') log.errors.push(`${p.entry.text} ${p.entry.url ?? ''}`.slice(0, 300));
    if (m.method === 'Fetch.requestPaused') {
      const url = new URL(p.request.url);
      const here = url.hostname === '127.0.0.1' || url.protocol === 'data:';
      (here ? log.requests : log.blocked).push(`${p.request.method} ${p.request.url}`.slice(0, 200));
      log.sent.push({ method: p.request.method, url: p.request.url, headers: p.request.headers, body: p.request.postData ?? null, here });
      send(here ? 'Fetch.continueRequest' : 'Fetch.failRequest', here ? { requestId: p.requestId } : { requestId: p.requestId, errorReason: 'BlockedByClient' });
    }
  };
  for (const domain of ['Runtime', 'Log', 'Page', 'Network']) await send(`${domain}.enable`);
  await send('Fetch.enable', { patterns: [{ urlPattern: '*' }] });
  const run = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    return r.exceptionDetails ? `ERROR ${r.exceptionDetails.exception?.description}` : r.result?.value;
  };
  return {
    log,
    run,
    async open(url) {
      await send('Page.navigate', { url });
      await sleep(1500);
    },
    async click(selector, index = 0) {
      const found = await run(`(() => { const e = document.querySelectorAll(${JSON.stringify(selector)})[${index}]; if (!e) return false; e.click(); return true; })()`);
      await sleep(900);
      return found;
    },
    /** Types as a user does: the value, then the input and change events. */
    async fill(selector, value) {
      return run(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return false; e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event('input', { bubbles: true })); e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    },
    async screenshot(path) {
      const r = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true });
      writeFileSync(path, Buffer.from(r.data, 'base64'));
    },
    /** What the screen says, and what happened since the last call. */
    async state(name, shots) {
      if (shots) await this.screenshot(join(shots, `${name}.png`));
      const text = await run(`document.body.innerText.replace(/\\s+/g, ' ').slice(0, 700)`);
      const labels = await run(`[...document.querySelectorAll('[data-not-converted]')].map((e) => e.getAttribute('data-not-converted'))`);
      const out = { name, url: await run('location.pathname'), text, notConverted: labels.length, labels: [...new Set(labels)].slice(0, 6), errors: log.errors.splice(0), requests: log.requests.splice(0).filter((r) => !r.includes('/assets/')), blocked: log.blocked.splice(0) };
      console.log(JSON.stringify(out));
      return out;
    },
    close() {
      child.kill();
      try {
        rmSync(profile, { recursive: true, force: true });
      } catch {
        // Chrome may still be writing; the folder is in the temporary directory.
      }
    },
  };
}
