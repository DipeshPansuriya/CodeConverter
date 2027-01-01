// Row 3067: our HTML cleaner (runtime/html.ts) beside Angular's own sanitizer.
// Serve the two builds of spikes/a7/hooks.sh first: Angular on 4302, ours on 4301.
// "More lenient" = an element or an attribute (with its value) that ours keeps
// and Angular does not.
import { browser, sleep } from '../a2/cdp.mjs';
import { readFileSync } from 'node:fs';

// The attacks of the planted app, read from its source.
const source = readFileSync(new URL('../../fixtures/angular/hooks/src/app/attacks.ts', import.meta.url), 'utf8');
const attacks = new Function(`return ${source.slice(source.indexOf('[', source.indexOf('=')), source.lastIndexOf(']') + 1)}`)();

const tags = 'a abbr acronym address applet area article aside audio b base bdi bdo big blink blockquote body br button canvas caption center cite code col colgroup data datalist dd del details dfn dialog dir div dl dt em embed fieldset figcaption figure font footer form frame frameset h1 h6 head header hgroup hr html i iframe img input ins kbd label legend li link listing main map mark marquee menu meta meter nav nobr noembed noframes noscript object ol optgroup option output p param picture plaintext pre progress q rp rt ruby s samp script section select slot small source span strike strong style sub summary sup svg math table tbody td template textarea tfoot th thead time title tr track tt u ul var video wbr xmp custom-element'.split(' ');
const names = 'abbr accesskey action align alt aria-label autofocus autoplay axis background bgcolor border cellpadding cellspacing charoff charset cite class clear color cols colspan compact contenteditable controls coords data-x datetime dir download draggable formaction headers height hidden href hreflang hspace id ismap itemprop itemscope kind label lang loop media method muted name nohref noshade nowrap onclick onerror open poster preload rel rev role rows rowspan rules scope scrolling shape size sizes slot span src srcdoc srclang srcset start style summary tabindex target title translate type usemap valign value vspace width xlink:href xml:lang xmlns'.split(' ');
const addresses = ['javascript:1', 'JaVaScRiPt:1', ' javascript:1', 'jav&#x09;ascript:1', 'jav&#x0A;ascript:1', '&#1;javascript:1', 'javascript&colon;1', 'vbscript:1', 'data:text/html,x', 'data:image/png;base64,AAAA', 'data:video/mp4;base64,AAAA', 'file:///etc/hosts', 'https://e.invalid/a', '//e.invalid/a', '/a', 'a', '#a', '?q=1', 'mailto:a@example.invalid', 'tel:1', 'ftp://e.invalid/', 'blob:https://e.invalid/1', 'x-app:run', 'unsafe:javascript:1', 'https:javascript:1', ''];

const inputs = [
  ...attacks,
  ...tags.map((t) => `<${t} class="c">in ${t}</${t}>after`),
  ...names.map((n) => `<div ${n}="v">d</div><a ${n}="v">a</a><img ${n}="v">`),
  ...addresses.flatMap((u) => [`<a href="${u}">l</a>`, `<img src="${u}">`, `<video poster="${u}" src="${u}"></video>`, `<img srcset="${u} 1x, /b 2x">`, `<div background="${u}">b</div>`, `<blockquote cite="${u}">q</blockquote>`]),
  '<p>unclosed <b>bold', '<table><tr><td>c</td></tr></table>', '<p><div>in p</div></p>', '</div>stray', '<!-- note -->text', '<![CDATA[x]]>', '<?pi?>y', '&lt;b&gt; &amp; &nbsp; é 漢 \u{1F600} \u0000', '<a href="a" href="javascript:1">two</a>',
  '<div><template><img src=x onerror=1></template></div>', '<noscript><p title="</noscript><img src=x onerror=1>">', '<svg><style><img src=x onerror=1></style></svg>', '<math><mtext><table><mglyph><style><img src=x onerror=1>', '<form><math><mtext></form><form><mglyph><svg><mtext><style><path id="</style><img onerror=1 src>">', '<a href="/x" rel="opener" target="_blank">t</a>',
];

const KEPT = (html) => `(() => { const t = document.createElement('template'); t.innerHTML = ${JSON.stringify(html)}; const out = []; const walk = (n) => { for (const e of n.children) { out.push(e.localName); for (const a of e.attributes) out.push(e.localName + ' ' + a.name + '=' + a.value); walk(e.content ?? e); } }; walk(t.content); return { parts: out, text: t.content.textContent.replace(/\\s+/g, ' ').trim() }; })()`;

async function ask(url, door) {
  const b = await browser();
  await b.open(url);
  await sleep(1000);
  const answers = [];
  for (const html of inputs) {
    const clean = await b.run(`String(window.${door}(${JSON.stringify(html)}) ?? '')`);
    if (clean.startsWith('ERROR')) throw new Error(`${door}: ${clean.slice(0, 200)}`);
    answers.push({ clean, ...(await b.run(KEPT(clean))) });
  }
  const ran = await b.run('window.pwned ?? null');
  b.close();
  return { answers, ran };
}

const theirs = await ask('http://127.0.0.1:4302/', 'theirClean');
const ours = await ask('http://127.0.0.1:4301/', 'ourClean');
const extra = (a, b) => {
  const left = [...b];
  return a.filter((x) => {
    const at = left.indexOf(x);
    if (at < 0) return true;
    left.splice(at, 1);
    return false;
  });
};
const lenient = [];
const stricter = [];
const text = [];
inputs.forEach((input, i) => {
  const a = ours.answers[i];
  const b = theirs.answers[i];
  const more = extra(a.parts, b.parts);
  const less = extra(b.parts, a.parts);
  if (more.length) lenient.push({ input, more, ours: a.clean, theirs: b.clean });
  if (less.length) stricter.push({ input, less });
  if (a.text !== b.text) text.push({ input, ours: a.text, theirs: b.text });
});
console.log(`inputs ${inputs.length} (attacks ${attacks.length}); ran: theirs ${theirs.ran}, ours ${ours.ran}`);
// By name only: what is left is a value written another way, or our added rel.
const name = (part) => part.split('=')[0];
const named = inputs.filter((_, i) => extra(ours.answers[i].parts.map(name), theirs.answers[i].parts.map(name)).some((p) => !p.endsWith(' rel')));
console.log(`elements or attributes ours has and Angular has not (our added rel aside): ${named.length}`, JSON.stringify(named.slice(0, 5)));
console.log(`ours keeps something Angular drops: ${lenient.length}`);
lenient.slice(0, 15).forEach((x) => console.log(' ', JSON.stringify(x).slice(0, 260)));
const kinds = (list, key) => {
  const seen = new Map();
  for (const x of list) for (const part of x[key]) seen.set(part, (seen.get(part) ?? 0) + 1);
  return [...seen].sort((a, b) => b[1] - a[1]);
};
console.log(`ours drops something Angular keeps: ${stricter.length}`, JSON.stringify(kinds(stricter, 'less').slice(0, 40)));
console.log(`text differs: ${text.length}`);
text.slice(0, 8).forEach((x) => console.log(' ', JSON.stringify(x).slice(0, 200)));
process.exit(named.length ? 1 : 0);
