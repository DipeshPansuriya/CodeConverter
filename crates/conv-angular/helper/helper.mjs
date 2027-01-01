// Reads Angular templates with Angular's own compiler (ours, never the project's).
// JSON on stdin, JSON on stdout. Reads only files under `root`; runs nothing of them.
import { closeSync, openSync, readFileSync, readSync, realpathSync } from 'node:fs';
import { resolve, sep } from 'node:path';
import { emit } from './emit.mjs';

const MAX_TEMPLATE = 1024 * 1024;
const MAX_DEPTH = 200;
const KINDS = new Set(['Element', 'Template', 'Content', 'Text', 'BoundText', 'Icu',
  'IfBlock', 'IfBlockBranch', 'ForLoopBlock', 'ForLoopBlockEmpty', 'SwitchBlock',
  'SwitchBlockCaseGroup', 'SwitchBlockCase', 'SwitchExhaustiveCheck', 'DeferredBlock',
  'DeferredBlockPlaceholder', 'DeferredBlockLoading', 'DeferredBlockError',
  'LetDeclaration', 'UnknownBlock', 'Component', 'HostElement']);
const NESTED = ['branches', 'groups', 'cases', 'children', 'empty', 'placeholder', 'loading', 'error'];

const input = JSON.parse(readFileSync(0, 'utf8'));
const root = realpathSync(input.root);
const ng = await import(input.compiler === 22 ? 'compiler22' : 'compiler21');

function template(component) {
  if (component.template !== undefined) return component.template;
  const full = realpathSync(resolve(root, component.templatePath));
  if (!full.startsWith(root + sep)) throw new Error('the template is outside the project');
  return readUpTo(full, MAX_TEMPLATE);
}

// The limit is applied to the bytes read, so a file that grows cannot pass it.
function readUpTo(file, limit) {
  const bytes = Buffer.alloc(limit + 1);
  const fd = openSync(file, 'r');
  let length = 0;
  try {
    let read;
    while (length < bytes.length && (read = readSync(fd, bytes, length, bytes.length - length, null)) > 0) length += read;
  } finally {
    closeSync(fd);
  }
  if (length > limit) throw new Error('the template is too large');
  return bytes.toString('utf8', 0, length);
}

const declarations = new Map(input.declarations.map((d) => [d.id, d]));
const properties = (names) => ({ hasBindingPropertyName: (n) => names.includes(n) });

function bind(nodes, scope) {
  const matcher = new ng.SelectorMatcher();
  const pipes = new Map();
  for (const id of scope) {
    const d = declarations.get(id);
    if (!d) continue;
    if (d.pipe) pipes.set(d.pipe, id);
    if (!d.selector) continue;
    matcher.addSelectables(ng.CssSelector.parse(d.selector), [{
      id, ref: { key: id }, name: d.name, selector: d.selector, isComponent: d.component, isStructural: false,
      inputs: properties(d.inputs), outputs: properties(d.outputs),
      exportAs: d.exportAs ? d.exportAs.split(',') : null,
      animationTriggerNames: null, ngContentSelectors: null, preserveWhitespaces: false,
    }]);
  }
  const bound = new ng.R3TargetBinder(matcher).bind({ template: nodes });
  const named = bound.getUsedPipes();
  return {
    uses: [...new Set([
      ...bound.getUsedDirectives().map((d) => d.id),
      ...named.filter((n) => pipes.has(n)).map((n) => pipes.get(n)),
    ])].sort(),
    pipes: named.filter((n) => !pipes.has(n)).sort(),
  };
}

const at = (node) => (node.sourceSpan ?? node.startSourceSpan)?.start;
const names = (list) => (list ?? []).map((a) => a.name);
const source = (value) => value?.source ?? undefined;

function read(nodes, seen, depth) {
  const out = [];
  for (const node of nodes) {
    if (!node) continue;
    const kind = node.constructor.name.replace(/\$\d+$/, '');
    seen.total += 1;
    const start = at(node);
    const line = start ? start.line + 1 : 0;
    if (!KINDS.has(kind) || kind === 'UnknownBlock' || depth > MAX_DEPTH) {
      seen.listed.push({ kind, line });
      continue;
    }
    const entry = { kind, line, column: start ? start.col + 1 : 0 };
    if (node.name !== undefined) entry.name = node.name;
    if (kind === 'Content') entry.select = node.selector;
    if (node.attributes?.length) entry.attributes = names(node.attributes);
    if (node.templateAttrs?.length) entry.structural = names(node.templateAttrs);
    if (node.inputs?.length) entry.inputs = node.inputs.map((i) => ({ name: i.name, value: source(i.value) }));
    if (node.outputs?.length) entry.outputs = node.outputs.map((o) => ({ name: o.name, value: source(o.handler) }));
    if (node.references?.length) entry.references = names(node.references);
    if (node.variables?.length) entry.variables = names(node.variables);
    if (kind === 'BoundText') entry.value = source(node.value);
    if (node.expression?.source) entry.value = node.expression.source;
    if (kind === 'ForLoopBlock') Object.assign(entry, { name: node.item.name, track: source(node.trackBy) });
    const inside = NESTED.flatMap((key) => (Array.isArray(node[key]) ? node[key] : node[key] ? [node[key]] : []))
      .filter((child) => typeof child === 'object' && child.sourceSpan !== undefined);
    if (inside.length) entry.children = read(inside, seen, depth + 1);
    out.push(entry);
  }
  return out;
}

/** The `<ng-content>` selectors of each component, for where content goes. */
const slots = new Map();
function contentSlots(nodes, out) {
  for (const node of nodes) {
    if (!node) continue;
    if (node.constructor.name.startsWith('Content') && !out.includes(node.selector)) out.push(node.selector);
    contentSlots(['children', 'branches', 'groups', 'cases'].flatMap((k) => node[k] ?? []).concat(node.empty ?? []), out);
  }
  return out;
}
const parse = (component) => ng.parseTemplate(template(component), component.templatePath ?? component.id, { preserveWhitespaces: false });
function slotsOf(id) {
  if (!slots.has(id)) {
    const component = input.components.find((c) => c.id === id);
    slots.set(id, component ? contentSlots(parse(component).nodes, []) : []);
  }
  return slots.get(id);
}

/** TSX of one template, with a status for every node `read` counted. */
function converted(component, nodes) {
  const out = emit(ng, nodes, { ...component, slots: slotsOf(component.id) }, declarations, slotsOf);
  const counts = { converted: 0, check: 0, left: 0 };
  const count = (list) => {
    for (const node of list) {
      if (!node) continue;
      counts[out.status.get(node) ?? 'left'] += 1;
      count(NESTED.flatMap((key) => (Array.isArray(node[key]) ? node[key] : node[key] ? [node[key]] : []))
        .filter((child) => typeof child === 'object' && child.sourceSpan !== undefined));
    }
  };
  count(nodes);
  // What was never reached lies inside a part that is left, and is counted there.
  return { body: out.body, notes: out.notes, used: [...out.used.keys()], locals: out.locals, tags: out.tags, builtIn: out.builtIn, counts };
}

const components = input.components.map((component) => {
  const result = { id: component.id, errors: [], uses: [], pipes: [], tree: [], total: 0, listed: [] };
  try {
    const parsed = ng.parseTemplate(template(component), component.templatePath ?? component.id, {
      preserveWhitespaces: false,
    });
    result.errors = (parsed.errors ?? []).map((e) => ({
      message: e.msg.split('\n')[0],
      line: (e.span?.start.line ?? 0) + 1,
    }));
    const seen = { total: 0, listed: result.listed };
    result.tree = read(parsed.nodes, seen, 0);
    result.total = seen.total;
    Object.assign(result, bind(parsed.nodes, component.scope));
    if (input.emit && !result.errors.length) result.react = converted(component, parsed.nodes);
  } catch (error) {
    result.errors.push({ message: String(error.message).split('\n')[0], line: 0 });
  }
  return result;
});

process.stdout.write(JSON.stringify({ components }));
