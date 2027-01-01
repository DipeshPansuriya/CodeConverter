// Turns the compiler's template tree into TSX. Whatever is not known to behave
// the same is a visible placeholder or a listed note; nothing is left out quietly.

class Unsupported extends Error {}
const no = (why) => { throw new Unsupported(why); };
const kindOf = (node) => node.constructor.name.replace(/\$\d+$/, '');
// A string literal for the written code. `<`, `>` and the two line separators are
// escaped too, so the literal stays inert wherever the file's text ends up.
const ESCAPED = { '<': '\\u003C', '>': '\\u003E', '\u2028': '\\u2028', '\u2029': '\\u2029' };
const q = (text) => JSON.stringify(text).replace(/[<>\u2028\u2029]/g, (c) => ESCAPED[c]);
const lineOf = (node) => (node.sourceSpan ?? node.startSourceSpan)?.start.line + 1 || 0;
const RANK = { converted: 0, check: 1, left: 2 };

const PLAIN_PROPS = new Set(['id', 'value', 'checked', 'disabled', 'hidden', 'title', 'alt', 'name', 'type', 'placeholder',
  'src', 'href', 'readOnly', 'readonly', 'required', 'tabIndex', 'tabindex', 'selected', 'multiple', 'textContent', 'htmlFor',
  'width', 'height', 'rows', 'cols', 'maxLength', 'minLength', 'min', 'max', 'step', 'autofocus', 'action']);
const PROP_NAMES = { readonly: 'readOnly', tabindex: 'tabIndex' };
const RESOURCE = { iframe: ['src'], frame: ['src'], embed: ['src'], object: ['data'], script: ['src'], link: ['href'], base: ['href'] };
/** Names a template gives a meaning of its own: no DOM property of that name is set. */
const NOT_DOM = new Set(['ngClass', 'ngStyle', 'routerLink', 'queryParams', 'fragment', 'routerLinkActive',
  'routerLinkActiveOptions', 'formGroup', 'formControl', 'formControlName', 'ngModel']);
const plainName = (name) => name.replace(/^:([a-z]+):/, '$1:');
const PIPES = new Set(['uppercase', 'lowercase', 'titlecase', 'json', 'slice', 'date']);

/** An expression of the template as TypeScript. `scope` maps template names to local names. */
function printer(env) {
  function print(ast, scope) {
    const p = (a) => print(a, scope);
    const list = (a) => a.map(p).join(', ');
    const receiver = (r) => (['ImplicitReceiver', 'ThisReceiver'].includes(kindOf(r)) ? null : p(r));
    const read = (node, safe) => {
      const to = receiver(node.receiver);
      if (to !== null) return `${to}${safe ? '?.' : '.'}${node.name}`;
      if (kindOf(node.receiver) === 'ImplicitReceiver' && scope.has(node.name)) return scope.get(node.name);
      if (env.named?.has(node.name) && !scope.has(node.name)) return env.named.get(node.name).as;
      if (env.references.has(node.name) && !scope.has(node.name)) no(`the template reference #${node.name} is read`);
      return `c.${node.name}`;
    };
    switch (kindOf(ast)) {
      case 'ASTWithSource': return p(ast.ast);
      case 'PropertyRead': return read(ast, false);
      case 'SafePropertyRead': return read(ast, true);
      case 'PropertyWrite': return `${read(ast, false)} = ${p(ast.value)}`;
      case 'KeyedRead': return `${p(ast.receiver)}[${p(ast.key)}]`;
      case 'SafeKeyedRead': return `${p(ast.receiver)}?.[${p(ast.key)}]`;
      case 'KeyedWrite': return `${p(ast.receiver)}[${p(ast.key)}] = ${p(ast.value)}`;
      case 'Call':
        if (kindOf(ast.receiver) === 'PropertyRead' && ast.receiver.name === '$any' && ast.args.length === 1) return `(${p(ast.args[0])} as any)`;
        return `${p(ast.receiver)}(${list(ast.args)})`;
      case 'SafeCall': return `${p(ast.receiver)}?.(${list(ast.args)})`;
      case 'LiteralPrimitive': return ast.value === undefined ? 'undefined' : q(ast.value);
      case 'LiteralArray': return `[${list(ast.expressions)}]`;
      case 'LiteralMap': return `{${ast.keys.map((k, i) => (k.kind === 'spread' ? `...${p(ast.values[i])}` : `${q(k.key)}: ${p(ast.values[i])}`)).join(', ')}}`;
      case 'Conditional': return `(${p(ast.condition)} ? ${p(ast.trueExp)} : ${p(ast.falseExp)})`;
      case 'Binary': return `(${p(ast.left)} ${ast.operation} ${p(ast.right)})`;
      case 'PrefixNot': return `!${p(ast.expression)}`;
      case 'Unary': return `${ast.operator}${p(ast.expr)}`;
      case 'TypeofExpression': return `typeof ${p(ast.expression)}`;
      case 'ParenthesizedExpression': return `(${p(ast.expression)})`;
      case 'NonNullAssert': return `${p(ast.expression)}!`;
      case 'Interpolation':
        return ast.strings.map((s, i) => [s ? q(s) : null, i < ast.expressions.length ? `ng.text(${p(ast.expressions[i])})` : null]
          .filter(Boolean).join(' + ')).filter(Boolean).join(' + ') || '""';
      case 'BindingPipe': {
        const value = p(ast.exp);
        const args = ast.args.map(p);
        const at = q(`p${env.next()}`);
        if (ast.name === 'async') return `ng.async(${at}, ${value})`;
        const own = env.pipes.get(ast.name);
        if (own) {
          if (own.stubbed) no(`the pipe "${ast.name}" is not converted`);
          return `ng.pipe(${at}, ${env.use(own)}, ${[value, ...args].join(', ')})`;
        }
        if (!PIPES.has(ast.name)) no(`the pipe "${ast.name}" is not converted`);
        if (ast.name === 'date') env.check('the date pipe: only the en-US named formats, check the text');
        env.builtIn = true;
        return `builtIn.${ast.name}(${[value, ...args].join(', ')})`;
      }
      default: return no(`an expression of the kind ${kindOf(ast)}`);
    }
  }
  return print;
}

/** `;` separated statements of an event handler. */
function statements(print, handler, scope) {
  const ast = handler.ast ?? handler;
  if (kindOf(ast) === 'Chain') return ast.expressions.map((e) => print(e, scope));
  return [print(ast, scope)];
}

export function emit(ng, parsed, component, declarations, slotsOf) {
  const notes = [];
  const used = new Map();
  const status = new Map();
  const tags = new Set();
  let counter = 0;
  let current = null;
  const set = (node, level) => {
    if (!status.has(node) || RANK[level] > RANK[status.get(node)]) status.set(node, level);
  };
  const note = (level, line, what) => notes.push({ level, line, what });
  const env = {
    references: new Set(),
    pipes: new Map(),
    builtIn: false,
    next: () => ++counter,
    use: (d) => { used.set(d.id, d.alias); return d.alias; },
    check: (what) => { if (current) { set(current, 'check'); note('check', lineOf(current), what); } },
  };
  const print = printer(env);
  const matcher = new ng.SelectorMatcher();
  for (const id of component.scope) {
    const d = declarations.get(id);
    if (!d) continue;
    if (d.pipe) env.pipes.set(d.pipe, d);
    else if (d.selector) matcher.addSelectables(ng.CssSelector.parse(d.selector), d);
  }
  const references = (nodes) => nodes.forEach((n) => {
    (n.references ?? []).forEach((r) => env.references.add(r.name));
    references([...(n.children ?? []), ...(n.branches ?? []), ...(n.groups ?? []), ...(n.cases ?? []), ...(n.empty ? [n.empty] : [])]);
  });
  references(parsed);
  // `<ng-template #name>` outside blocks with variables: a local of the view.
  const named = new Map();
  const collect = (nodes, local) => nodes.forEach((n) => {
    const kind = kindOf(n);
    if (kind === 'Template' && !n.templateAttrs?.length && n.tagName === 'ng-template' && !local) {
      (n.references ?? []).forEach((r) => named.set(r.name, { node: n, as: `tpl_${r.name.replace(/\W/g, '_')}` }));
    }
    const inner = local || kind === 'ForLoopBlock' || (kind === 'Template' && (n.variables ?? []).length > 0) || (kind === 'IfBlockBranch' && !!n.expressionAlias);
    collect([...(n.children ?? []), ...(n.branches ?? []), ...(n.groups ?? []), ...(n.cases ?? []), ...(n.empty ? [n.empty] : [])], inner);
  });
  collect(parsed, false);
  env.named = named;

  const matches = (element, extra) => {
    const selector = new ng.CssSelector();
    selector.setElement(element.name ?? element.tagName ?? 'ng-template');
    const add = (name, value) => {
      selector.addAttribute(name, value ?? '');
      if (name === 'class') (value ?? '').split(/\s+/).filter(Boolean).forEach((c) => selector.addClassName(c));
    };
    (element.attributes ?? []).forEach((a) => add(a.name, a.value));
    (element.inputs ?? []).filter((i) => i.type === 0 || i.type === 5).forEach((i) => add(i.name));
    (element.outputs ?? []).forEach((o) => add(o.name));
    (extra ?? []).forEach((a) => add(a.name, typeof a.value === 'string' ? a.value : ''));
    const found = [];
    matcher.match(selector, (_s, d) => found.includes(d) || found.push(d));
    return found;
  };

  const placeholder = (node, what) => {
    set(node, 'left');
    note('left', lineOf(node), what);
    return `<NotConverted what={${q(`${what} (template line ${lineOf(node)})`)}} />`;
  };
  const fragment = (parts) => (parts.length === 1 && parts[0].startsWith('<') ? parts[0] : `<>${parts.join('\n')}</>`);
  const nodesOf = (nodes, scope) => nodes.map((n) => one(n, scope)).filter(Boolean);
  // Its own key, so that no element of one branch is used again by another: Angular destroys a branch.
  const keyed = (nodes, scope) => `<Fragment key="b${++counter}">${nodesOf(nodes, scope).join('\n')}</Fragment>`;

  function one(node, scope) {
    const before = current;
    current = node;
    set(node, 'converted');
    try {
      return dispatch(node, scope);
    } catch (error) {
      if (!(error instanceof Unsupported)) throw error;
      return placeholder(node, error.message);
    } finally {
      current = before;
    }
  }

  function dispatch(node, scope) {
    const p = (ast, s = scope) => print(ast, s);
    switch (kindOf(node)) {
      case 'Text': return `{${q(node.value)}}`;
      case 'BoundText': return `{${p(node.value)}}`;
      case 'Element': return element(node, scope);
      case 'Template': return template(node, scope);
      case 'Content': {
        const slot = component.slots.indexOf(node.selector);
        const fallback = node.children?.length ? keyed(node.children, scope) : 'null';
        return `{content[${slot}] ?? ${fallback}}`;
      }
      case 'IfBlock': {
        let out = 'null';
        for (const branch of [...node.branches].reverse()) {
          set(branch, 'converted');
          const inner = new Map(scope);
          const alias = branch.expressionAlias?.name;
          if (alias) inner.set(alias, alias);
          const body = keyed(branch.children, inner);
          if (!branch.expression) out = body;
          else if (alias) out = `((${alias}: any) => (${alias} ? ${body} : ${out}))(${p(branch.expression)})`;
          else out = `(${p(branch.expression)} ? ${body} : ${out})`;
        }
        return `{${out}}`;
      }
      case 'ForLoopBlock': {
        const inner = new Map(scope);
        const item = node.item.name;
        inner.set(item, item);
        const values = { $index: '$index', $count: '$count', $first: '($index === 0)', $last: '($index === $count - 1)', $even: '($index % 2 === 0)', $odd: '($index % 2 === 1)' };
        for (const [name, value] of Object.entries(values)) inner.set(name, value);
        for (const v of node.contextVariables ?? []) if (values[v.value]) inner.set(v.name, values[v.value]);
        const track = node.trackBy ? p(node.trackBy, new Map([...inner, ['$index', '$index']])) : '$index';
        const body = nodesOf(node.children, inner).join('\n');
        let empty = '';
        if (node.empty) {
          set(node.empty, 'converted');
          empty = `, () => ${keyed(node.empty.children, scope)}`;
        }
        return `{ng.for(${p(node.expression)}, (${item}: any, $index: number) => ${track}, (${item}: any, $index: number, $count: number, key: string) => (<Fragment key={key}>${body}</Fragment>)${empty})}`;
      }
      case 'SwitchBlock': {
        const groups = node.groups ?? node.cases.map((c) => ({ cases: [c], children: c.children, own: c }));
        let fallback = 'null';
        const built = groups.map((group) => {
          const body = keyed(group.children, scope);
          if (!group.own) set(group, 'converted');
          group.cases.forEach((c) => set(c, 'converted'));
          if (group.cases.some((c) => !c.expression)) fallback = body;
          return { tests: group.cases.filter((c) => c.expression).map((c) => `value === ${p(c.expression)}`), body };
        });
        let out = fallback;
        for (const g of built.reverse()) if (g.tests.length) out = `(${g.tests.join(' || ')}) ? ${g.body} : ${out}`;
        return `{((value: any) => ${out})(${p(node.expression)})}`;
      }
      case 'DeferredBlock': return placeholder(node, '@defer');
      default: return no(`${kindOf(node)} in the template`);
    }
  }

  /** The body of a template as a function of its context. */
  function drawn(node, scope, children) {
    const inner = new Map(scope);
    const lets = (node.variables ?? []).map((v) => {
      inner.set(v.name, v.name);
      return `const ${v.name}: any = context?.[${q(v.value || '$implicit')}];`;
    });
    return `(context: any) => { ${lets.join(' ')} return ${keyed(children, inner)}; }`;
  }

  function template(node, scope) {
    const attrs = node.templateAttrs ?? [];
    if (!attrs.length) {
      if (node.tagName !== 'ng-template') return no(`<${node.tagName}> of this form`);
      if (node.inputs?.length || node.outputs?.length) return no('<ng-template> with bindings');
      if (!(node.references ?? []).some((r) => env.named.get(r.name)?.node === node)) return no('<ng-template> that is only shown by code');
      return '';
    }
    const own = matches({ name: 'ng-template', attributes: [], inputs: [] }, attrs).filter((d) => !d.component);
    if (own.length > 1) return no(`two directives on *${attrs[0].name}`);
    const inside = node.tagName === 'ng-template' ? no('<ng-template> with a directive') : node.children;
    const bound = Object.fromEntries(attrs.map((a) => [a.name, a.value]));
    const inner = new Map(scope);
    const name = attrs[0].name;
    if (own.length) {
      const dir = own[0];
      if (dir.stubbed) return no(`the directive ${dir.name} is not converted`);
      if (node.outputs?.length) return no(`the outputs of *${name}`);
      const inputs = attrs.filter((a) => dir.inputs.includes(a.name))
        .map((a) => `${q(a.name)}: ${typeof a.value === 'string' ? q(a.value) : print(a.value, scope)}`);
      return `<Dir of={${env.use(dir)}} parent={ng} inputs={{${inputs.join(', ')}}} template={${drawn(node, scope, inside)}} />`;
    }
    if (name === 'ngTemplateOutlet') {
      const context = bound.ngTemplateOutletContext ? print(bound.ngTemplateOutletContext, scope) : '{}';
      nodesOf(inside, scope);
      return `{ng.outlet(${print(bound.ngTemplateOutlet, scope)}, ${context})}`;
    }
    if (name === 'rxLet') {
      // Shown once the first value is there, whatever the value is.
      if (Object.keys(bound).some((k) => k !== 'rxLet')) return no('*rxLet with other templates or a strategy');
      const variables = node.variables ?? [];
      variables.forEach((v) => inner.set(v.name, v.name));
      const lets = variables.map((v) => `const ${v.name}: any = value;`).join(' ');
      env.check('*rxLet: an error or the end of the stream shows nothing new');
      return `{((value: any) => { if (value === undefined) return null; ${lets} return ${keyed(inside, inner)}; })(ng.first(${q(`p${env.next()}`)}, ${print(bound.rxLet, scope)}))}`;
    }
    if (name === 'ngIf') {
      if (bound.ngIfThen) return no('*ngIf with then');
      const other = bound.ngIfElse ? `ng.outlet(${print(bound.ngIfElse, scope)}, {})` : 'null';
      const variables = node.variables ?? [];
      variables.forEach((v) => inner.set(v.name, v.name));
      const body = keyed(inside, inner);
      const condition = print(bound.ngIf, scope);
      if (!variables.length) return `{${condition} ? ${body} : ${other}}`;
      return `{((value: any) => { if (!value) return ${other}; ${variables.map((v) => `const ${v.name}: any = value;`).join(' ')} return ${body}; })(${condition})}`;
    }
    if (name === 'ngFor') {
      const values = { $implicit: 'item', index: '$index', count: '$count', first: '($index === 0)', last: '($index === $count - 1)', even: '($index % 2 === 0)', odd: '($index % 2 === 1)' };
      for (const v of node.variables ?? []) {
        if (!values[v.value]) return no(`*ngFor variable ${v.value}`);
        inner.set(v.name, v.value === '$implicit' ? v.name : values[v.value]);
      }
      const item = (node.variables ?? []).find((v) => v.value === '$implicit')?.name ?? 'item';
      // Without trackBy Angular keeps an element with its item, not with its place.
      const key = bound.ngForTrackBy ? `(${print(bound.ngForTrackBy, scope)})($index, ${item})` : item;
      const body = nodesOf(inside, inner).join('\n');
      return `{ng.for(${print(bound.ngForOf, scope)}, (${item}: any, $index: number) => ${key}, (${item}: any, $index: number, $count: number, key: string) => (<Fragment key={key}>${body}</Fragment>))}`;
    }
    return no(`the structural directive *${name}`);
  }

  function element(node, scope) {
    const tag = node.name.replace(/^:[a-z]+:/, '');
    const p = (ast, s = scope) => print(ast, s);
    if (tag === 'ng-template') return no('<ng-template>');
    // The name is written into the code as it is.
    if (!/^[a-zA-Z][a-zA-Z0-9-]*$/.test(tag)) return no('an element whose name is not a plain name');
    const found = matches(node);
    const directive = found.find((d) => !d.component);
    if (directive) return no(`<${tag}> uses the directive ${directive.name} of the project`);
    const comp = found.find((d) => d.component);
    if (comp?.stubbed) return no(`the component ${comp.name} is not converted`);
    if (tag === 'router-outlet') {
      nodesOf(node.children, scope);
      return '<RouterOutlet parent={ng} />';
    }
    const attrs = [], props = [], classes = [], styles = [], on = [], inputs = [], outputs = [], extra = [];
    let html = false;
    const names = new Set([...node.attributes.map((a) => a.name), ...node.inputs.map((i) => i.name)]);
    const inputType = node.attributes.find((a) => a.name === 'type')?.value;
    const group = (name) => {
      if (!current.form) no(`${name} outside a [formGroup]`);
      return current.form;
    };
    for (const a of node.attributes) {
      const name = plainName(a.name);
      if (comp?.inputs.includes(name)) inputs.push(`${q(name)}: ${q(a.value)}`);
      // Written plainly, the attribute also stays on the element, as in Angular.
      else if (name === 'routerLink') { attrs.push(`${q('routerlink')}: ${q(a.value)}`); extra.push(`routerLink: ${q(a.value)}`); }
      else if (name === 'routerLinkActive') { attrs.push(`${q('routerlinkactive')}: ${q(a.value)}`); extra.push(`active: ${q(a.value)}`); }
      else if (name === 'formControlName') { attrs.push(`${q('formcontrolname')}: ${q(a.value)}`); extra.push(`control: control(${group(name)}.controls[${q(a.value)}])`); }
      else if (name === 'ngModel') env.check('ngModel without a binding');
      else if (name.startsWith('on')) { set(node, 'check'); note('check', lineOf(node), `the attribute ${name} was not copied`); }
      else {
        if (name.startsWith('i18n')) env.check('translation marks (i18n) are not converted');
        attrs.push(`${q(name)}: ${q(a.value)}`);
      }
    }
    for (const input of node.inputs) {
      const { type } = input;
      const name = plainName(input.name);
      const two = type === 5;
      const lower = name.toLowerCase();
      if (['outerhtml', 'srcdoc'].includes(lower)) return no(`[${name}]: there is no sanitizer equal to Angular's`);
      if (lower === 'innerhtml') {
        if (name !== 'innerHTML' || type !== 0 || comp || node.name.startsWith(':') || ['script', 'style', 'iframe', 'object', 'embed'].includes(tag)) return no(`[${name}] on <${tag}>`);
        props.push(`"innerHTML": ${p(input.value)}`);
        env.check("[innerHTML] is cleaned by our copy of Angular's rules");
        html = true;
        continue;
      }
      if (RESOURCE[tag]?.includes(lower)) return no(`[${name}] of <${tag}> loads code or a page`);
      if (lower.startsWith('on') && type !== 2) return no(`a binding to the attribute ${name}`);
      if (type === 4 || type === 6) { env.check(`the animation ${name} is not converted`); continue; }
      // Angular's own table says what each bound attribute of each element may do
      // (3 script, 5 an address code is loaded from, 6 never bound, 1 markup).
      if ([0, 1, 5].includes(type) && !comp?.inputs.includes(name) && !(type !== 1 && NOT_DOM.has(name))) {
        const contexts = [input.securityContext].flat();
        if (contexts.some((x) => x === 3 || x === 5 || x === 6) || (contexts.includes(1) && lower !== 'innerhtml'))
          return no(`[${name}] on <${tag}>: Angular does not let this be bound as it is`);
      }
      const value = p(input.value);
      if (type === 2) classes.push(`${q(name)}: ${value}`);
      else if (type === 3) styles.push(`${q(input.unit ? `${name}.${input.unit}` : name)}: ${value}`);
      else if (type === 1) attrs.push(`${q(name)}: ${value}`);
      else if (comp?.inputs.includes(name)) {
        inputs.push(`${q(name)}: ${value}`);
        if (two) outputs.push(`${q(`${name}Change`)}: ($event: any) => { ${value} = $event; }`);
      } else if (name === 'ngClass') classes.push(`"": ${value}`);
      else if (name === 'ngStyle') styles.push(`...(${value})`);
      else if (name === 'routerLink') extra.push(`routerLink: ${value}`);
      else if (name === 'queryParams' && names.has('routerLink')) extra.push(`queryParams: ${value}`);
      else if (name === 'fragment' && names.has('routerLink')) extra.push(`fragment: ${value}`);
      else if (name === 'routerLinkActive') extra.push(`active: ${value}`);
      else if (name === 'routerLinkActiveOptions') extra.push(`activeExact: (${value})?.exact`);
      else if (name === 'formGroup') { extra.push(`control: control(${value})`); env.check('forms run on the ported form model: check them'); }
      else if (name === 'formControl') { extra.push(`control: control(${value})`); env.check('forms run on the ported form model: check them'); }
      else if (name === 'formControlName') extra.push(`control: control(${group(name)}.controls[${value}])`);
      else if (name === 'ngModel') {
        const event = inputType === 'checkbox' || tag === 'select' ? 'change' : 'input';
        const read = inputType === 'checkbox' ? '$event.target.checked' : inputType === 'number' ? '($event.target.value === "" ? null : Number($event.target.value))' : '$event.target.value';
        props.push(inputType === 'checkbox' ? `checked: ${value}` : `value: ${value} ?? ""`);
        if (two) on.push(`${q(event)}: ($event: any) => { ${value} = ${read}; }`);
        env.check('ngModel: check the typing behaviour');
      } else {
        if (comp) env.check(`[${name}] is not an input of ${comp.name}`);
        else if (!PLAIN_PROPS.has(name) && !name.startsWith('aria') && !name.startsWith('data')) env.check(`[${name}] is set as a property of <${tag}>`);
        if (name.startsWith('aria-')) attrs.push(`${q(name)}: ${value}`);
        else props.push(`${q(PROP_NAMES[name] ?? name)}: ${value}`);
      }
    }
    for (const output of node.outputs) {
      if (output.type === 2) continue; // the other half of [( )]
      if (output.type !== 0 || output.target) return no(`the event (${output.target ? `${output.target}:` : ''}${output.name})`);
      const inner = new Map([...scope, ['$event', '$event']]);
      const body = statements(print, output.handler, inner);
      if (comp?.outputs.includes(output.name)) outputs.push(`${q(output.name)}: ($event: any) => { ${body.join('; ')}; }`);
      else {
        const event = output.name === 'ngSubmit' ? 'submit' : output.name;
        const last = body.pop();
        const stop = output.name === 'ngSubmit' ? '$event.preventDefault(); ' : '';
        on.push(`${q(event)}: ($event: any) => { ${stop}${body.map((b) => `${b}; `).join('')}return ${last}; }`);
      }
    }
    // A form with Angular's forms never leaves the page on submit.
    if (tag === 'form' && (names.has('formGroup') || !names.has('action')) && !on.some((o) => o.startsWith('"submit"'))) on.push('"submit": () => false');
    // Angular turns the browser's own checks off on the forms it takes over.
    if (tag === 'form' && (names.has('formGroup') || !names.has('action')) && !names.has('ngNativeValidate')) attrs.push(`${q('novalidate')}: ${q('')}`);
    const spec = [['attrs', attrs], ['props', props], ['classes', classes], ['styles', styles], ['on', on]]
      .filter(([, l]) => l.length).map(([k, l]) => `${k}: {${l.join(', ')}}`).concat(extra);
    if (extra.some((e) => e.startsWith('control:'))) env.check('forms run on the ported form model: check them');
    const own = node.inputs.find((i) => i.name === 'formGroup');
    const groupExpr = own ? p(own.value) : node.form;
    const give = (children) => children.forEach((c) => {
      c.form = groupExpr;
      give([...(c.children ?? []), ...(c.branches ?? []), ...(c.groups ?? []), ...(c.cases ?? []), ...(c.empty ? [c.empty] : [])]);
    });
    if (own) give(node.children);
    if (comp) {
      const slots = slotsOf(comp.id);
      const content = slots.map(() => []);
      for (const child of node.children) {
        const slot = slotFor(slots, child);
        const out = one(child, scope);
        if (slot >= 0) content[slot].push(out);
        else { set(child, 'check'); note('check', lineOf(child), `content that <${tag}> does not show`); }
      }
      const parts = [`of={${env.use(comp)}}`, 'parent={ng}'];
      if (inputs.length) parts.push(`inputs={{${inputs.join(', ')}}}`);
      if (outputs.length) parts.push(`outputs={{${outputs.join(', ')}}}`);
      if (spec.length) parts.push(`host={{${spec.join(', ')}}}`);
      if (content.some((c) => c.length)) parts.push(`content={[${content.map((c) => (c.length ? fragment(c) : 'undefined')).join(', ')}]}`);
      return `<Ng ${parts.join(' ')} />`;
    }
    if (tag.includes('-')) {
      if (!['ng-container'].includes(tag)) { tags.add(tag); env.check(`<${tag}> is not a component of the project`); }
    }
    const children = nodesOf(node.children, scope);
    if (html) children.length = 0; // Angular writes over them too.
    if (tag === 'ng-container') {
      if (spec.length) return no('<ng-container> with bindings');
      return fragment(children);
    }
    const ref = spec.length || component.scoped ? ` ref={ng.el(${spec.length ? `{${spec.join(', ')}}` : ''})}` : '';
    return children.length ? `<${tag}${ref}>${children.join('\n')}</${tag}>` : `<${tag}${ref} />`;
  }

  /** The `<ng-content>` of a component that takes a child, by Angular's selectors. */
  function slotFor(slots, child) {
    const selector = new ng.CssSelector();
    selector.setElement(child.name ?? 'ng-template');
    for (const a of child.attributes ?? []) {
      selector.addAttribute(a.name, a.value);
      if (a.name === 'class') a.value.split(/\s+/).filter(Boolean).forEach((c) => selector.addClassName(c));
    }
    for (const [i, slot] of slots.entries()) {
      if (slot === '*') continue;
      const m = new ng.SelectorMatcher();
      m.addSelectables(ng.CssSelector.parse(slot), true);
      if (m.match(selector, () => {})) return i;
    }
    return slots.indexOf('*');
  }

  const templates = [...new Set(named.values())].map((t) => {
    current = t.node;
    return `const ${t.as} = ng.template(${q(t.as)}, ${drawn(t.node, new Map(), t.node.children)});`;
  });
  current = null;
  const body = nodesOf(parsed, new Map());
  return { status, notes, used, tags: [...tags], builtIn: env.builtIn, locals: templates.join('\n'), body: fragment(body) };
}
