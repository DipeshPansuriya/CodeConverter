// Row 3067: the same steps in the old Angular build and in the converted React
// build, one after the other on the same address, each against a fresh copy of
// the same made-up database; then what differs.
//   node spikes/a7/compare.mjs <old dist> <new dist> <api binary> <run folder> [out.json] [only,names]
//
// Stripped before comparing, and nothing else:
//   attributes _ngcontent-*, _nghost-*, ng-version, ng-reflect-*
//   comment nodes, <script> <style> <link>, whitespace-only text
//   runs of whitespace (to one space), empty class and style, order of attributes and classes
// Requests compared are those not for the app's own files; left out of them are
// the headers User-Agent and sec-ch-ua*, and the value of a token.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { writeFileSync } from 'node:fs';
import { extname, join, normalize, resolve } from 'node:path';
import { browser, sleep } from '../a2/cdp.mjs';
import { API, fresh, start, stop } from './api.mjs';

const [oldDist, newDist, binary, runFolder, out, only] = process.argv.slice(2);
const AT = 'http://127.0.0.1:4300';
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.ico': 'image/x-icon' };
const policy = `default-src 'self'; connect-src 'self' ${API}; img-src 'self' data:; style-src 'self' 'unsafe-inline'; form-action 'self'; frame-src 'none'; object-src 'none'`;

async function serve(folder) {
  const server = createServer(async (request, response) => {
    const path = normalize(decodeURIComponent(new URL(request.url, AT).pathname));
    let file = join(folder, path);
    let body = await readFile(file).catch(() => null);
    if (body === null) body = await readFile((file = join(folder, 'index.html')));
    response.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream', 'content-security-policy': policy, 'cache-control': 'no-store' });
    response.end(body);
  });
  await new Promise((done) => server.listen(4300, '127.0.0.1', done));
  return server;
}

// Runs in the page: one line per element and text, with the state of each form control.
const TREE = `(() => {
  const lines = [];
  const walk = (node, depth) => {
    const pad = ' '.repeat(depth);
    if (node.nodeType === 3) {
      const text = node.data.replace(/\\s+/g, ' ').trim();
      if (text) lines.push(pad + '"' + text + '"');
      return;
    }
    if (node.nodeType !== 1 || /^(SCRIPT|STYLE|LINK)$/.test(node.tagName)) return;
    const attributes = [...node.attributes]
      .filter((a) => !/^(_ngcontent-|_nghost-|ng-version$|ng-reflect-)/.test(a.name))
      .map((a) => [a.name, a.name === 'class' ? [...new Set(a.value.split(/\\s+/).filter(Boolean))].sort().join(' ') : a.value])
      .filter(([n, v]) => v !== '' || (n !== 'class' && n !== 'style'))
      .sort()
      .map(([n, v]) => ' ' + n + '=' + JSON.stringify(v));
    let state = '';
    if (/^(INPUT|TEXTAREA|SELECT)$/.test(node.tagName)) state += ' .value=' + JSON.stringify(node.value) + (node.checked ? ' .checked' : '') + (node.validity.valid ? '' : ' .invalid');
    if (node.matches(':disabled')) state += ' .disabled';
    lines.push(pad + node.tagName.toLowerCase() + attributes.join('') + state);
    node.childNodes.forEach((child) => walk(child, depth + 1));
  };
  walk(document.body, 0);
  return lines;
})()`;

const jwt = /eyJ[\w-]+\.[\w-]+\.[\w-]+/g;
const masked = (value) => String(value).replace(jwt, '<token>');

/** Until the page and its requests stand still. */
async function settle(b) {
  let last = '';
  let quiet = 0;
  for (let i = 0; i < 40 && quiet < 3; i++) {
    await sleep(250);
    const now = `${b.log.sent.length} ${await b.run('document.body.innerHTML')}`;
    quiet = now === last ? quiet + 1 : 0;
    last = now;
  }
}

async function snap(b, name) {
  await settle(b);
  const requests = b.log.sent
    .splice(0)
    .filter((r) => !r.url.startsWith(`${AT}/`) && !r.url.startsWith('data:'))
    .map((r) => {
      const url = new URL(r.url);
      const headers = Object.entries(r.headers)
        .map(([k, v]) => [k.toLowerCase(), masked(v)])
        .filter(([k]) => k !== 'user-agent' && !k.startsWith('sec-ch-ua'))
        .sort()
        .map(([k, v]) => `${k}: ${v}`);
      return `${r.method} ${r.here ? '' : url.origin}${url.pathname}${url.search} {${headers.join('; ')}} ${masked(r.body ?? '')}`;
    });
  return {
    name,
    dom: (await b.run(TREE)).map(masked),
    shown: masked(await b.run(`document.body.innerText.replace(/\\s+/g, ' ').trim()`)),
    requests,
    navigation: [await b.run('location.pathname + location.search + location.hash'), `history ${await b.run('history.length')}`, `title ${await b.run('document.title')}`, `stored ${await b.run('JSON.stringify(Object.keys(localStorage).sort())')}`],
    errors: b.log.errors.splice(0).filter((e) => !/Content Security|ERR_BLOCKED|BlockedByClient/.test(e)),
  };
}

const PASSWORD = 'made-up-pass-1';
const type = (b, placeholder, value) => b.fill(`[placeholder="${placeholder}"]`, value);
async function signIn(b, name = 'author', password = PASSWORD) {
  await b.open(`${AT}/login`);
  await settle(b);
  await type(b, 'Email', `${name}@example.test`);
  await type(b, 'Password', password);
  await b.click('button[type="submit"]');
  await settle(b);
}

// name -> steps; `see` takes a snapshot.
const scenarios = {
  async anonymous(b, see) {
    for (const path of ['/', '/article/made-up-12', '/profile/author', '/profile/author/favorites', '/login', '/register', '/tag/odd', '/no-such-page', '/article/no-such']) {
      await b.open(AT + path);
      await see(`signed out ${path}`);
    }
  },
  async guarded(b, see) {
    for (const path of ['/settings', '/editor', '/editor/made-up-1']) {
      await b.open(AT + path);
      await see(`direct link signed out ${path}`);
    }
    await signIn(b);
    b.log.sent.splice(0);
    for (const path of ['/settings', '/editor', '/editor/made-up-1', '/login', '/register']) {
      await b.open(AT + path);
      await see(`direct link signed in ${path}`);
    }
  },
  async register(b, see) {
    await b.open(`${AT}/register`);
    await see('register empty');
    await type(b, 'Username', 'newcomer');
    await type(b, 'Email', 'newcomer@example.test');
    await see('register half filled');
    await type(b, 'Password', PASSWORD);
    await see('register filled');
    await b.click('button[type="submit"]');
    await see('after register');
    await b.click('a[href="/settings"]');
    await see('settings by link');
  },
  async wrongLogin(b, see) {
    await signIn(b, 'author', 'not-the-password');
    await see('wrong login');
  },
  async rejected(b, see) {
    await b.open(`${AT}/register`);
    await type(b, 'Username', 'author');
    await type(b, 'Email', 'author@example.test');
    await type(b, 'Password', PASSWORD);
    await b.click('button[type="submit"]');
    await see('rejected sign-up');
  },
  async actions(b, see) {
    await signIn(b, 'reader');
    await see('home signed in');
    await b.click('a[href="/article/made-up-12"]');
    await see('article signed in');
    await b.click('app-favorite-button button');
    await see('favorited');
    await b.click('app-follow-button button');
    await see('follow toggled');
    await b.fill('textarea', 'A made-up comment');
    await see('comment typed');
    await b.click('form.comment-form button[type="submit"]');
    await see('commented');
    await b.click('.ion-trash-a');
    await see('comment deleted');
  },
  async editThenNew(b, see) {
    await signIn(b);
    await b.click('a[href="/article/made-up-12"]');
    await settle(b);
    await b.click('a[href="/editor/made-up-12"]');
    await see('editing an existing article');
    await b.click('a[href="/editor"]');
    await see('then new article');
    await type(b, 'Article Title', 'A new one');
    await type(b, "What's this article about?", 'About it');
    await type(b, 'Write your article (in markdown)', 'Body');
    await b.click('form button[type="button"]');
    await see('published');
  },
  async paging(b, see) {
    await b.open(`${AT}/`);
    await see('page 1');
    await b.click('.pagination .page-link', 1);
    await see('page 2');
    await b.click('.pagination .page-link', 0);
    await see('page 1 again');
  },
  async feeds(b, see) {
    await signIn(b, 'reader');
    await b.click('.feed-toggle .nav-link', 0);
    await see('your feed');
    await b.click('.feed-toggle .nav-link', 1);
    await see('global feed');
    await b.click('.sidebar .tag-pill', 0);
    await see('a tag');
    await b.click('.feed-toggle .nav-link', 1);
    await see('global feed again');
    await b.click('a.navbar-brand');
    await see('home by brand');
  },
  async signOut(b, see) {
    await signIn(b);
    await b.click('a[href="/settings"]');
    await settle(b);
    await b.click('.btn-outline-danger');
    await see('sign-out on a private page');
    await b.run('history.back()');
    await see('back after sign-out');
  },
  async backForward(b, see) {
    await b.open(`${AT}/`);
    await settle(b);
    await b.click('a[href="/article/made-up-12"]');
    await see('to article');
    await b.click('a[href="/profile/author"]');
    await see('to profile');
    await b.run('history.back()');
    await see('back');
    await b.run('history.back()');
    await see('back again');
    await b.run('history.forward()');
    await see('forward');
  },
};

async function walk(folder) {
  const server = await serve(folder);
  const seen = {};
  for (const [scenario, steps] of Object.entries(scenarios)) {
    if (only && !only.split(',').includes(scenario)) continue;
    fresh(runFolder);
    const api = await start(binary, runFolder, 'run.db');
    const b = await browser();
    try {
      await steps(b, async (name) => (seen[`${scenario}: ${name}`] = await snap(b, name)));
    } finally {
      b.close();
      await stop(api);
    }
  }
  server.closeAllConnections();
  await new Promise((done) => server.close(done));
  return seen;
}

// Lines of one list that are not in the other, in order (longest common run of lines).
function diff(a, b) {
  const table = Array.from({ length: a.length + 1 }, () => new Array(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) table[i][j] = a[i] === b[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
  const lines = [];
  for (let i = 0, j = 0; i < a.length || j < b.length; ) {
    if (i < a.length && j < b.length && a[i] === b[j]) i++, j++;
    else if (j >= b.length || (i < a.length && table[i + 1][j] >= table[i][j + 1])) lines.push(`- ${a[i++]}`);
    else lines.push(`+ ${b[j++]}`);
  }
  return lines;
}

const then = await walk(resolve(oldDist));
const now = await walk(resolve(newDist));
const report = {};
for (const name of Object.keys(then)) {
  const a = then[name];
  const b = now[name];
  report[name] = {
    dom: diff(a.dom, b.dom),
    shown: a.shown === b.shown ? [] : [`- ${a.shown.slice(0, 400)}`, `+ ${b.shown.slice(0, 400)}`],
    requests: diff(a.requests, b.requests),
    navigation: diff(a.navigation, b.navigation),
    errors: a.errors.length === b.errors.length ? [] : [...a.errors.map((e) => `- ${e.slice(0, 160)}`), ...b.errors.map((e) => `+ ${e.slice(0, 160)}`)],
  };
  const d = report[name];
  console.log([name, ...['dom', 'shown', 'requests', 'navigation', 'errors'].map((k) => `${k} ${d[k].length ? `DIFF ${d[k].length}` : 'same'}`)].join(' | '), `| ${a.requests.length} requests`);
}
if (out) writeFileSync(out, JSON.stringify(report, null, 1));
process.exit(0);
