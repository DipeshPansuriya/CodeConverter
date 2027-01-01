// Row 3050: every screen of the converted sample, signed out and signed in.
import { browser, sleep } from './cdp.mjs';

const shots = new URL('./look/shots', import.meta.url).pathname;
const at = 'http://127.0.0.1:4300';
const b = await browser();
const user = `viewer${Date.now() % 100000}`;
for (const [name, path] of [['home', '/'], ['article', '/article/made-up-1'], ['profile', '/profile/author'], ['login', '/login'], ['register', '/register'], ['settings-signed-out', '/settings'], ['editor-signed-out', '/editor']]) {
  await b.open(at + path);
  await b.state(name, shots);
}
await b.open(`${at}/register`);
await b.fill('input[placeholder="Username"]', user);
await b.fill('input[placeholder="Email"]', `${user}@example.test`);
await b.fill('input[placeholder="Password"]', 'made-up-pass-1');
await b.click('button[type="submit"]');
await sleep(1500);
await b.state('after-register', shots);
for (const [name, path] of [['settings', '/settings'], ['editor', '/editor'], ['article-signed-in', '/article/made-up-1']]) {
  await b.open(at + path);
  await b.state(name, shots);
}
console.log('favorite clicked', await b.click('app-favorite-button button'));
await b.state('favorited', shots);
console.log('comment typed', await b.fill('textarea', 'A made-up comment'));
await b.click('form.comment-form button[type="submit"]');
await b.state('commented', shots);
await b.open(`${at}/`);
await b.state('home-signed-in', shots);
b.close();
process.exit(0);
