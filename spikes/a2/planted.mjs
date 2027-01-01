// Row 3050: the planted app in Chrome. Converts nothing itself; serve the built
// output of fixtures/angular/hooks on 4301 first.
import assert from 'node:assert/strict';
import { browser } from './cdp.mjs';

const b = await browser();
await b.open('http://127.0.0.1:4301/');
const has = (id) => b.run(`!!document.querySelector('${id}')`);
const hooks = () => b.log.console.splice(0);
const failed = [];
const check = (name, got, want) => {
  try {
    assert.deepEqual(got, want);
    console.log('ok', name);
  } catch {
    failed.push(name);
    console.log('FAILED', name, JSON.stringify(got));
  }
};
// A refused address is tried and refused by the page's policy, as in Angular.
check('no errors at start', b.log.errors.filter((e) => !e.includes('Content Security Policy')), []);
// Angular's documented order (angular.dev, component lifecycle); not yet compared with a running Angular app.
check('hooks at start', hooks(), ['parent constructor', 'parent ngOnInit', 'child constructor', 'child ngOnChanges one', 'child ngOnInit', 'child ngAfterViewInit', 'parent ngAfterViewInit']);
check('signed out', [await has('p#secret'), await has('#visitor'), await has('#guest')], [false, true, true]);
await b.click('#toggle');
check('signed in', [await has('p#secret'), await has('#visitor'), await has('#guest')], [true, false, false]);
await b.click('#rename');
check('input changes later', [await b.run(`document.querySelector('p#secret')?.textContent`), await b.run(`document.querySelector('.line').textContent`), hooks()], ['only for members two', 'drawn! two', ['child ngOnChanges two']]);
await b.click('#toggle');
check('signed out again', [await has('p#secret'), await has('#guest')], [false, true]);
await b.click('#remove');
check('destroy', hooks(), ['child ngOnDestroy']);
const inside = await b.run(`[...document.querySelectorAll('.attack')].map((e) => e.innerHTML)`);
check('nothing ran', await b.run('window.pwned ?? null'), null);
check('every attack drawn', inside.length, 21);
check('clobbering keeps the text', inside.slice(18, 20), ['one comment', 'two']);
check('named target', inside[20], '<a href="https://e.invalid/" target="win1" rel="nofollow noopener">named</a>');
check('no bound svg animation', await b.run(`document.querySelector('animate[values]') !== null`), false);
await b.fill('#password', 'TYPEDPASSWORD');
await b.fill('#legacy input', 'TYPEDPASSWORD');
await b.click('#sign');
check('nothing of the signed in branch stays', await b.run(`[document.body.innerHTML.includes('PRIVATE<'), !!document.querySelector('.only-members'), [...document.querySelectorAll('input')].map((i) => i.value).join(''), !!document.querySelector('#away')]`), [false, false, '', true]);
await b.open('http://127.0.0.1:4301/admin');
check('a spread guard keeps the page closed', [await has('#admin'), await b.run(`document.querySelector('[data-not-converted]') !== null`)], [false, true]);
// Another route of the same component gets a new one; a new parameter keeps it.
await b.open('http://127.0.0.1:4301/mine');
const page = () => b.run(`[document.querySelector('#data')?.textContent ?? null, document.querySelector('#note')?.value ?? null]`);
await b.fill('#note', 'TYPED-ON-MINE');
await b.click('#to-theirs');
check('another route, a new component', await page(), ['data of theirs', '']);
await b.click('#to-one');
await b.fill('#note', 'TYPED-ON-ONE');
await b.click('#to-two');
check('another parameter, the same component', await page(), ['data of item/1', 'TYPED-ON-ONE']);
b.log.errors.splice(0);
await b.click('#to-broken');
check('a part that fails is closed, the rest runs', await b.run(`[!!document.querySelector('#toggle'), !!document.querySelector('#half'), document.body.textContent.includes('BOOM-PRIVATE'), !!document.querySelector('[data-not-converted]')]`), [true, false, false, true]);
await b.click('#to-mine');
check('the next page is drawn', await page(), ['data of mine', '']);
await b.open('http://127.0.0.1:4301/indexed');
check('a list read by index closes only its route', await b.run(`[!!document.querySelector('#toggle'), !!document.querySelector('#admin'), !!document.querySelector('[data-not-converted]')]`), [true, false, true]);
// By the elements and attributes on the page, not by the text of the markup.
const bad = await b.run(`[...document.querySelectorAll('.attack *')].flatMap((e) => [
  /^(script|style|svg|math|iframe|object|embed|form|input|button|base|meta|template|noscript)$/i.test(e.tagName) ? e.tagName : null,
  ...[...e.attributes].filter((a) => /^on|^(id|name|style|data-x|contenteditable)$/.test(a.name) || (/^(href|src|poster)$/.test(a.name) && /^\\s*(javascript|java\\tscript|vbscript)/i.test(a.value))).map((a) => e.tagName + ' ' + a.name),
]).filter(Boolean)`);
check('nothing dangerous kept', bad, []);
check('what Angular gives', inside.slice(0, 3), ['<p>kept <b>bold</b></p>', '<img src="x" alt="a">', '<a href="unsafe:javascript:window.pwned=3">link</a>']);
check('outside requests', b.log.blocked, []);
b.close();
console.log(failed.length ? `${failed.length} failed` : 'all passed');
process.exit(failed.length ? 1 : 0);
