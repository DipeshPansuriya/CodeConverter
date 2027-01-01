'use strict';
// Every name of the project is data and goes on screen as text only.
const read = id => JSON.parse(document.getElementById(id).textContent);
const data = read('data');
const status = new Map(Object.entries(read('status')));
const main = document.querySelector('main');
const nav = document.querySelector('nav');
const PAGE = 200;

// word and mark, so that colour is never the only sign
const WORDS = {
  converted: ['', 'Converted'],
  needs_review: ['', 'Written, please check'],
  manual: ['', 'Left for you'],
  not_needed: ['', 'Not needed'],
  declaration: ['', 'Declaration without a body'],
  waiting: ['', 'Waiting'],
  working: ['', 'Being converted'],
  other: ['', 'Not converted yet'],
};
const stateOf = f => {
  const s = status.get(f.id);
  return Object.hasOwn(WORDS, s) ? s : 'other';
};

function fill(node, attrs, kids) {
  for (const [key, value] of Object.entries(attrs || {})) node.setAttribute(key, value);
  for (const kid of kids) {
    if (kid !== null && kid !== undefined) node.append(kid instanceof Node ? kid : String(kid));
  }
  return node;
}
const h = (tag, attrs, ...kids) => fill(document.createElement(tag), attrs, kids);
const s = (tag, attrs, ...kids) => fill(document.createElementNS('http://www.w3.org/2000/svg', tag), attrs, kids);
const cut = (text, max) => (text.length > max ? text.slice(0, max - 1) + '…' : text);
// the end of a folder name tells the boxes apart
const tail = (text, max) => (text.length > max ? '…' + text.slice(1 - max) : text);
const many = (n, word) =>`${n} ${word}${n === 1 ? '' : 's'}`;
const fnName = f => (f.start ? 'start-up statements' : f.name);
const inType = f => (f.type && f.name.startsWith(`${f.type}.`) ? f.name.slice(f.type.length + 1) : f.name);
const mark = f => {
  const [, word] = WORDS[stateOf(f)];
  return h('span', {class: `s-${stateOf(f)}`}, `${word}: `);
};
const boxLink = i => h('a', {href: `#m${i}`}, data.boxes[i].name);
const fnLink = i => h('a', {href: `#f${i}`, title: data.fns[i].at}, fnName(data.fns[i]));
const joined = list => (list.length ? list.flatMap((x, i) => (i ? [', ', x] : [x])) : ['-']);

// The same three words as every other place; blue is what has Rust code.
const toWrite = fns => fns.filter(f => !['declaration', 'not_needed'].includes(stateOf(f))).length;
const inState = (fns, state) => fns.filter(f => stateOf(f) === state).length;
const hasCode = f => stateOf(f) === 'converted' || stateOf(f) === 'needs_review';
const plainName = name => name.split('/').pop().replace(/[._-]+/g, ' ').replace(/([a-z0-9])([A-Z])/g, '$1 $2').trim() || name;

function tile(i) {
  const fns = data.fns.filter(f => f.box === i && !f.start);
  const done = fns.filter(hasCode).length;
  const todo = toWrite(fns);
  const said = todo === 0 ? 'Nothing to write here'
    : ['converted', 'needs_review', 'manual'].map(state => `${inState(fns, state)} ${WORDS[state][1].toLowerCase()}`).join('; ');
  // Every state with its number, for a screen reader as for the eye above.
  const states = new Map();
  for (const x of fns) states.set(stateOf(x), (states.get(stateOf(x)) || 0) + 1);
  const each = [...states].map(([state, n]) => `${n} ${WORDS[state][1].toLowerCase()}`).join('; ');
  const label = `${plainName(data.boxes[i].name)}, ${many(fns.length, 'function')}: ${each}`;
  return h('a', {class: 'card tile', href: `#m${i}`, 'aria-label': label},
    h('h3', {}, plainName(data.boxes[i].name)),
    h('p', {class: 'mu'}, data.boxes[i].name),
    h('progress', {max: Math.max(1, todo), value: done, 'aria-label': said}),
    h('p', {}, said));
}

function map() {
  return h('div', {class: 'cards'}, ...data.boxes.map((b, i) => tile(i)));
}

function overview() {
  // The boxes, as ANALYSIS.md counts them: start-up statements are no function.
  const total = data.boxes.reduce((sum, b) => sum + b.functions, 0);
  const starts = data.fns.filter(f => f.start).length;
  const done = new Map();
  for (const f of data.fns.filter(f => !f.start)) done.set(stateOf(f), (done.get(stateOf(f)) || 0) + 1);
  const said = [...done].map(([state, n]) => `${n} ${WORDS[state][1].toLowerCase()}`).join(', ');
  const todo = toWrite(data.fns.filter(f => !f.start));
  const apart = total - todo;
  return [
    h('h2', {tabindex: -1}, data.title),
    h('p', {}, data.routes.length ? `${data.routes.length} web address${data.routes.length === 1 ? '' : 'es'} found. This page does not tell whether they answer: see REPORT.md.` : 'No web address was found.'),
    h('p', {}, `${many(data.boxes.length, 'part')}, ${many(todo, 'function')} to write, ${many(data.tables.length, 'table')}.`,
      apart ? ` ${apart} more need no code.` : '',
      status.has('#said') ? ` ${status.get('#said')}` : said ? ` Functions: ${said}.` : ''),
    starts ? h('p', {}, `Start-up code, apart from the functions: ${many(starts, 'file')} with statements that run when the app starts. It is not counted and not converted as a function.`) : null,
    h('p', {class: 'mu'}, 'Choose a part to see who uses it and what it uses.'),
    data.boxes.length ? map() : h('p', {}, 'No code was found.'),
  ];
}

function moduleView(i) {
  const box = data.boxes[i];
  const byType = new Map();
  const starts = [];
  data.fns.forEach((f, j) => {
    if (f.box !== i) return;
    if (f.start) {
      starts.push(j);
      return;
    }
    if (!byType.has(f.type)) byType.set(f.type, []);
    byType.get(f.type).push(j);
  });
  const near = (end, other) => data.deps.filter(d => d[end] === i).map(d =>
    h('span', {}, boxLink(d[other]), d[2] ? '' : ' (not certain)'));
  const routes = data.routes.filter(r => r.handlers.some(j => data.fns[j].box === i));
  const cards = [...byType].map(([type, fns]) => h('section', {class: 'card'},
    h('h3', {}, type || '(no class)'),
    h('ul', {}, ...fns.map(j => h('li', {}, mark(data.fns[j]), h('a', {href: `#f${j}`}, inType(data.fns[j])))))));
  return [
    h('h2', {tabindex: -1}, plainName(box.name)),
    h('p', {class: 'mu'}, box.name),
    h('div', {class: 'flow'},
      card('Used by', near(1, 0).map(x => h('li', {}, x)), 'No other part.'),
      h('section', {class: 'card here'}, h('h3', {}, 'This part'), h('p', {}, plainName(box.name))),
      card('Uses', near(0, 1).map(x => h('li', {}, x)), 'No other part.')),
    routes.length ? h('h3', {}, 'Routes answered here') : null,
    routes.length ? h('ul', {class: 'plain'}, ...routes.map(r => h('li', {}, `${r.method} ${r.path}`))) : null,
    h('h3', {}, `${many(toWrite(data.fns.filter(f => f.box === i && !f.start)), 'function')} to write`),
    h('div', {class: 'cards'}, ...cards),
    starts.length ? card('Start-up code', starts.map(j => h('li', {}, h('a', {href: `#f${j}`}, data.fns[j].at))), '') : null,
    box.types.length ? h('p', {class: 'mu'}, `Types with no function: ${box.types.join(', ')}`) : null,
  ];
}

function linkItem(exact, node) {
  return h('li', exact ? {} : {class: 'guess'}, node, exact ? '' : h('span', {class: 'mu'}, ' (not certain)'));
}

function card(title, items, empty) {
  return h('div', {class: 'card'}, h('h3', {}, title),
    items.length ? h('ul', {}, ...items) : h('p', {class: 'mu'}, empty));
}

function functionView(i) {
  const f = data.fns[i];
  const callers = [];
  data.fns.forEach((other, j) => {
    for (const [to, exact] of other.calls) if (to === i) callers.push(linkItem(exact, fnLink(j)));
  });
  const calls = f.calls.map(([to, exact]) => linkItem(exact, fnLink(to)));
  for (const u of f.unknown) {
    calls.push(h('li', {class: 'unknown'}, `${data.unread[u].what}`, h('span', {class: 'mu'}, ` (could not be read: ${data.unread[u].why})`)));
  }
  const tables = list => list.map(([t, exact]) => linkItem(exact, h('span', {class: 'name'}, data.tables[t].name)));
  const routes = data.routes.filter(r => r.handlers.includes(i)).map(r => `${r.method} ${r.path}`);
  return [
    h('h2', {tabindex: -1}, fnName(f)),
    h('p', {}, f.start ? 'Start-up code, not counted as a function, ' : mark(f), 'in part ', boxLink(f.box)),
    h('p', {class: 'mu'}, f.at),
    routes.length ? h('p', {}, `Answers: ${routes.join(', ')}`) : null,
    h('div', {class: 'flow'},
      card('Called by', callers, 'Nothing in the project that was read.'),
      h('section', {class: 'card'}, h('h3', {}, 'This function'), h('p', {}, fnName(f))),
      card('Calls', calls, 'Nothing in the project.')),
    h('div', {class: 'cards'},
      card('Reads from', tables(f.reads), 'No table.'),
      card('Writes to', tables(f.writes), 'No table.')),
  ];
}

// A table with a search box; long ones show a part at a time.
function searchable(title, note, head, rows, empty, loose) {
  const body = h('tbody', {});
  const count = h('p', {class: 'mu', role: 'status'});
  const more = h('button', {type: 'button'}, 'Show more');
  const search = h('input', {type: 'search', 'aria-label': `Search ${title.toLowerCase()}`, placeholder: 'Search'});
  let found = rows, shown = 0;
  const add = () => {
    for (const row of found.slice(shown, shown + PAGE)) {
      body.append(h('tr', {}, ...row.cells().map(c => h('td', {}, ...[c].flat()))));
    }
    shown = Math.min(shown + PAGE, found.length);
    more.hidden = shown >= found.length;
    count.textContent = `${shown} of ${found.length} shown`;
  };
  more.addEventListener('click', add);
  search.addEventListener('input', () => {
    const wanted = search.value.toLowerCase();
    found = rows.filter(r => r.text.toLowerCase().includes(wanted));
    shown = 0;
    body.replaceChildren();
    add();
  });
  add();
  return [
    h('h2', {tabindex: -1}, title),
    note ? h('p', {class: 'mu'}, note) : null,
    ...(rows.length ? [search, count,
      h('div', {class: 'scroll'}, h('table', loose ? {class: 'loose'} : {}, h('thead', {}, h('tr', {}, ...head.map(t => h('th', {scope: 'col'}, t)))), body)),
      more] : [h('p', {}, empty)]),
  ];
}

const tableNames = list => list.map(t => data.tables[t].name).join(', ') || '-';

function routesView() {
  const prefixes = [...new Set(data.routes.map(r => r.prefix).filter(Boolean))];
  const note = prefixes.length ? `The paths may miss a part at the start: ${prefixes.join('; ')}.` : '';
  const rows = data.routes.map(r => {
    const seen = r.guards.map(([name, known]) => (known ? name : `${name} (not known what it checks)`)).join(', ');
    const rest = r.not_known ? `not known (${r.not_known})` : '';
    const checks = [seen, seen && rest ? `also ${rest}` : rest].filter(Boolean).join('; ') || 'none seen';
    const text = [r.method, r.path, ...r.handlers.map(j => fnName(data.fns[j])), tableNames(r.reads), tableNames(r.writes), checks].join(' ');
    return {text, cells: () => [r.method, r.path, joined(r.handlers.map(fnLink)), tableNames(r.reads), tableNames(r.writes), checks]};
  });
  return searchable('Routes', note, ['Method', 'Path', 'Answered by', 'Reads', 'Writes', 'Checks before it'], rows, 'No route was found.');
}

function servicesView() {
  const rows = data.services.map(x => {
    const cells = [x.name, x.implemented_by.join(', ') || '-', x.used_by.join(', ') || '-', x.lifetime || '-'];
    return {text: cells.join(' '), cells: () => cells};
  });
  return searchable('Services', 'Parts of the project that other parts are given to work with.',
    ['Service', 'Done by', 'Used by', 'Lifetime'], rows, 'No service was found.');
}

function unreadView() {
  const rows = data.unread.map(u => ({text: `${u.what} ${u.place} ${u.why}`, cells: () => [u.what, u.place, u.why]}));
  return searchable('Could not be read', 'What the tool saw but could not follow. It did not guess.',
    ['What', 'Where', 'Why'], rows, 'Nothing: everything that was found could be followed.', true);
}

function leftOutView() {
  const rows = data.left_out.map(l => ({text: `${l.what} ${l.why}`, cells: () => [l.what, l.why]}));
  return searchable('Left out on purpose', 'Files that are not part of the application, such as tests. They are not converted.',
    ['File', 'Why'], rows, 'Nothing was left out.', true);
}

const TABS = [['#top', 'Overview'], ['#routes', `Web addresses (${data.routes.length})`]];
const MORE = [['#services', `Services (${data.services.length})`], ['#unread', `Could not be read (${data.unread.length})`],
  ['#left', `Left out on purpose (${data.left_out.length})`]];
const link = ([href, text]) => h('a', {href}, text);
const links = [...TABS, ...MORE].map(link);
nav.append(...links.slice(0, TABS.length), h('details', {}, h('summary', {}, 'More'), ...links.slice(TABS.length)));

function show(move) {
  const hash = location.hash || '#top';
  const at = Number(hash.slice(2));
  let view, tab = '#top';
  if (hash === '#routes') [view, tab] = [routesView(), hash];
  else if (hash === '#services') [view, tab] = [servicesView(), hash];
  else if (hash === '#unread') [view, tab] = [unreadView(), hash];
  else if (hash === '#left') [view, tab] = [leftOutView(), hash];
  else if (/^#m\d+$/.test(hash) && data.boxes[at]) view = moduleView(at);
  else if (/^#f\d+$/.test(hash) && data.fns[at]) view = functionView(at);
  else view = overview();
  main.replaceChildren(...view.filter(Boolean));
  for (const a of links) {
    if (a.getAttribute('href') === tab) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  }
  if (move) {
    window.scrollTo(0, 0);
    main.querySelector('h2').focus({preventScroll: true});
  }
}
window.addEventListener('hashchange', () => show(true));
show(false);
