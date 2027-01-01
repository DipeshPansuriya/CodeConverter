// Runs the program of a graph page on a stand-in document and prints, as JSON,
// the text a reader sees on the overview, in every module and on every tab.
'use strict';
const fs = require('fs');
const vm = require('vm');
const page = fs.readFileSync(process.argv[2], 'utf8');
const scripts = [...page.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\b[^>]*>/gi)];
const block = id => scripts.find(x => x[1].includes(`id="${id}"`))[2];

class El {
  constructor(tag) { this.tag = tag; this.attrs = {}; this.kids = []; this.on = {}; this.classList = {add() {}, remove() {}, toggle() {}}; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return this.attrs[k] ?? null; }
  removeAttribute(k) { delete this.attrs[k]; }
  append(...kids) { this.kids.push(...kids); }
  replaceChildren(...kids) { this.kids = kids; }
  addEventListener(type, run) { this.on[type] = run; }
  get children() { return this.kids.filter(k => k instanceof El); }
  get textContent() { return this.kids.map(k => (k instanceof El ? k.textContent : String(k))).join(''); }
  set textContent(text) { this.kids = [text]; }
  all(tag) { return this.children.flatMap(k => [...(k.tag === tag ? [k] : []), ...k.all(tag)]); }
  querySelector() { return {focus() {}}; }
}
const main = new El('main'), nav = new El('nav'), heard = {};
const document = {
  getElementById: id => ({textContent: block(id)}),
  querySelector: q => (q === 'main' ? main : nav),
  createElement: tag => new El(tag),
  createElementNS: (_, tag) => new El(tag),
};
const location = {hash: ''};
const window = {addEventListener: (type, run) => { heard[type] = run; }, scrollTo() {}};
vm.runInNewContext(scripts[scripts.length - 1][2], {document, location, window, Node: El, console});

const go = hash => { location.hash = hash; heard.hashchange(); return main; };
const texts = (el, tag) => el.all(tag).map(e => e.textContent);
const data = JSON.parse(block('data'));
const out = {
  overview: texts(go('#top'), 'p'),
  boxes: go('#top').all('a').filter(a => a.attrs['aria-label']).map(a => ({
    label: a.attrs['aria-label'],
    seen: a.textContent,
    text: texts(a, 'text')[1],
  })),
  nav: texts(nav, 'a'),
  modules: data.boxes.map((_, i) => {
    const view = go(`#m${i}`);
    return {
      titles: texts(view, 'h3'),
      cards: view.all('section').map(c => ({title: texts(c, 'h3')[0], items: c.all('li').length})),
    };
  }),
  tabs: Object.fromEntries(['routes', 'services', 'unread', 'left'].map(t => [t, texts(go(`#${t}`), 'p')])),
};
process.stdout.write(JSON.stringify(out));
