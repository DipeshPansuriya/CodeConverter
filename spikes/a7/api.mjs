// Row 3067: the converted RealWorld API, on a copy of a database of made-up rows.
//   node spikes/a7/api.mjs seed <binary> <folder>   makes <folder>/seed.db
import { spawn, execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { copyFileSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const API = 'http://127.0.0.1:4310';
const here = dirname(fileURLToPath(import.meta.url));
// Made for this run only, held in memory, written nowhere.
const keys = { Jwt__SigningKey: randomBytes(32).toString('base64'), PasswordHasher__LegacyKey: randomBytes(16).toString('hex') };

export async function start(binary, folder, db) {
  const child = spawn(binary, [], { cwd: folder, stdio: 'ignore', env: { PATH: '/usr/bin:/bin', ADDR: '127.0.0.1:4310', ConnectionStrings__Conduit: `Data Source=${join(folder, db)}`, ...keys } });
  for (let i = 0; i < 100; i++) {
    try {
      await fetch(`${API}/api/tags`);
      return child;
    } catch {
      await new Promise((done) => setTimeout(done, 100));
    }
  }
  throw new Error('the API did not start');
}
export async function stop(child) {
  const gone = new Promise((done) => child.on('exit', done));
  child.kill();
  await gone;
}
export function fresh(folder) {
  for (const end of ['', '-wal', '-shm']) rmSync(join(folder, `run.db${end}`), { force: true });
  copyFileSync(join(folder, 'seed.db'), join(folder, 'run.db'));
}

async function post(path, body, token) {
  const answer = await fetch(`${API}/api${path}`, { method: 'POST', headers: { 'content-type': 'application/json', ...(token && { authorization: `Token ${token}` }) }, body: body && JSON.stringify(body) });
  if (!answer.ok) throw new Error(`${path} answered ${answer.status}: ${await answer.text()}`);
  return answer.json();
}

if (process.argv[2] === 'seed' && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [binary, folder] = process.argv.slice(3);
  mkdirSync(folder, { recursive: true });
  for (const end of ['', '-wal', '-shm']) rmSync(join(folder, `seed.db${end}`), { force: true });
  execFileSync('/usr/bin/sqlite3', [join(folder, 'seed.db'), `.read ${join(here, '../b2live/schema.sql')}`]);
  const child = await start(binary, folder, 'seed.db');
  const user = async (name) => (await post('/users', { user: { username: name, email: `${name}@example.test`, password: 'made-up-pass-1' } })).user.token;
  const author = await user('author');
  const reader = await user('reader');
  for (let i = 1; i <= 12; i++) {
    await post('/articles', { article: { title: `Made up ${i}`, description: `About made up ${i}`, body: `# Heading ${i}\n\nSome **bold** text and a [link](https://example.invalid/).`, tagList: [i % 2 ? 'odd' : 'even', 'made'] } }, author);
  }
  await post('/articles/made-up-12/comments', { comment: { body: 'A seeded comment' } }, reader);
  await post('/profiles/author/follow', null, reader);
  await stop(child);
  execFileSync('/usr/bin/sqlite3', [join(folder, 'seed.db'), 'PRAGMA wal_checkpoint(TRUNCATE);']);
  console.log('seeded');
}
