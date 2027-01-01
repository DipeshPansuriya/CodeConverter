// What a converted template calls, and the host of a converted component.
/* eslint-disable @typescript-eslint/no-explicit-any */
import { Component, Fragment, createContext, useContext, useEffect, useRef, useSyncExternalStore, type ReactNode } from 'react';
import { isObservable } from 'rxjs';
import { Injector, OutputEmitter, SimpleChange, TemplateRef, ViewContainerRef, markDirty, renderVersion, runInInjectionContext, subscribeRender } from './core';
import { sanitizeUrl } from './sanitize';
import { sanitizeHtml } from './html';
import { linkTo, isActive } from './router';

export const InjectorContext = createContext<Injector | undefined>(undefined);

export interface ElementSpec {
  attrs?: Record<string, unknown>;
  props?: Record<string, unknown>;
  classes?: Record<string, unknown>;
  styles?: Record<string, unknown>;
  on?: Record<string, ($event: any) => unknown>;
  routerLink?: unknown;
  queryParams?: Record<string, unknown>;
  fragment?: string;
  active?: unknown;
  activeExact?: boolean;
  control?: (element: Element) => () => void;
}

const URL_NAMES = new Set(['href', 'src', 'action', 'formaction', 'xlink:href', 'cite', 'background', 'poster', 'data', 'ping']);
const NEVER = new Set(['innerhtml', 'outerhtml', 'srcdoc']);
const written = new WeakMap<Element, string>();

/** A bound value can never put markup or a script address on the page. */
function safe(name: string, value: unknown): unknown {
  const key = name.toLowerCase();
  if (NEVER.has(key) || key.startsWith('on')) return undefined;
  return URL_NAMES.has(key) && value != null ? sanitizeUrl(String(value)) : value;
}

function setAttribute(element: Element, name: string, value: unknown): void {
  if (value === null || value === undefined) element.removeAttribute(name);
  else if (name.startsWith('xlink:')) element.setAttributeNS('http://www.w3.org/1999/xlink', name, String(value));
  else element.setAttribute(name, String(value));
}

function apply(element: any, spec: ElementSpec, injector: Injector, scope: string | undefined): () => void {
  const ends: (() => void)[] = [];
  if (scope) element.setAttribute(scope, '');
  for (const [name, value] of Object.entries(spec.attrs ?? {})) {
    if (name === 'class') String(value).split(/\s+/).filter(Boolean).forEach((c) => element.classList.add(c));
    else setAttribute(element, name, safe(name, value));
  }
  for (const [name, value] of Object.entries(spec.props ?? {})) {
    if (name === 'innerHTML') {
      const html = sanitizeHtml(value === null || value === undefined ? '' : String(value));
      if (written.get(element) !== html) element.innerHTML = html;
      written.set(element, html);
      continue;
    }
    if (NEVER.has(name.toLowerCase()) || name.startsWith('on')) continue;
    element[name] = safe(name, value);
  }
  for (const [name, value] of Object.entries(spec.classes ?? {})) {
    if (name === '') {
      const list = typeof value === 'string' ? value.split(/\s+/) : Array.isArray(value) ? value.map(String) : [];
      const added = list.filter((c) => c && !element.classList.contains(c));
      added.forEach((c) => element.classList.add(c));
      ends.push(() => added.forEach((c) => element.classList.remove(c)));
      if (value && typeof value === 'object' && !Array.isArray(value)) {
        for (const [c, on] of Object.entries(value))
          c.split(/\s+/).filter(Boolean).forEach((one) => element.classList.toggle(one, !!on));
      }
    } else element.classList.toggle(name, !!value);
  }
  for (const [name, value] of Object.entries(spec.styles ?? {})) {
    const [property, unit] = name.split('.');
    element.style.setProperty(property!, value === null || value === undefined ? '' : `${value}${unit ?? ''}`);
  }
  for (const [name, run] of Object.entries(spec.on ?? {})) {
    const [type, ...keys] = name.split('.');
    const listen = (event: any) => {
      if (keys.length && !keys.every((k) => keyIs(event, k))) return;
      if (run(event) === false) event.preventDefault();
      markDirty();
    };
    element.addEventListener(type!, listen);
    ends.push(() => element.removeEventListener(type!, listen));
  }
  if (spec.routerLink !== undefined && spec.routerLink !== null) {
    ends.push(linkTo(element, injector, spec.routerLink, spec.queryParams, spec.fragment));
  }
  if (spec.control) ends.push(spec.control(element));
  if (spec.active !== undefined) {
    const names = (Array.isArray(spec.active) ? spec.active : String(spec.active).split(/\s+/)).filter(Boolean);
    const on = isActive(element, injector, spec.activeExact === true);
    names.forEach((c: string) => element.classList.toggle(c, on));
  }
  return () => ends.forEach((end) => end());
}

function keyIs(event: any, key: string): boolean {
  if (key === 'shift') return event.shiftKey;
  if (key === 'control') return event.ctrlKey;
  if (key === 'alt') return event.altKey;
  if (key === 'meta') return event.metaKey;
  const pressed = String(event.key).toLowerCase();
  return pressed === key || (key === 'space' && pressed === ' ') || (key === 'esc' && pressed === 'escape');
}

interface Cached {
  source: unknown;
  value: unknown;
  stop?: () => void;
  seen?: boolean;
}

/** One per component object: what its template remembers between renders. */
export class View {
  private readonly pipes = new Map<string, { args: unknown[]; pipe: any; value: unknown }>();
  private readonly streams = new Map<string, Cached>();
  constructor(
    readonly injector: Injector,
    readonly scope: string | undefined,
  ) {}

  el(spec: ElementSpec = {}): (element: Element | null) => void {
    return (element) => {
      if (element) return apply(element, spec, this.injector, this.scope);
      return undefined;
    };
  }
  private readonly named = new Map<string, TemplateRef<any>>();
  /** The same object on every render, so that an input holding it does not change. */
  template(at: string, draw: (context: any) => ReactNode): TemplateRef<any> {
    const kept = this.named.get(at) ?? new TemplateRef(draw);
    kept.ɵdraw = draw;
    this.named.set(at, kept);
    return kept;
  }
  private readonly ids = new WeakMap<object, string>();
  private made = 0;
  /** A key that is the same for the same value, and for the same object only. */
  id(value: unknown): string {
    if (!value || (typeof value !== 'object' && typeof value !== 'function')) return `${typeof value}:${String(value)}`;
    let id = this.ids.get(value as object);
    if (!id) this.ids.set(value as object, (id = `object:${++this.made}`));
    return id;
  }
  /** `*ngTemplateOutlet` and `else`: another template gets new elements. */
  outlet(template: TemplateRef<any> | null | undefined, context: unknown): ReactNode {
    return template ? <Fragment key={this.id(template)}>{template.ɵdraw(context)}</Fragment> : null;
  }
  text(value: unknown): string {
    return value === null || value === undefined ? '' : String(value);
  }
  for<T>(list: Iterable<T> | null | undefined, key: (item: T, $index: number) => unknown,
    draw: (item: T, $index: number, $count: number, key: string) => ReactNode, empty?: () => ReactNode): ReactNode {
    const items = list ? Array.from(list) : [];
    if (!items.length) return empty ? empty() : null;
    const seen = new Set<string>();
    return items.map((item, i) => {
      let id = this.id(key(item, i));
      if (seen.has(id)) id = `${id}#${i}`;
      seen.add(id);
      return draw(item, i, items.length, id);
    });
  }
  /** A pure pipe: run again only when an argument changes. */
  pipe(at: string, type: any, ...args: unknown[]): any {
    let kept = this.pipes.get(at);
    if (kept && kept.args.length === args.length && kept.args.every((a, i) => Object.is(a, args[i]))) return kept.value;
    const pipe = kept?.pipe ?? this.injector.create(type);
    const [value, ...rest] = args;
    const result = runInInjectionContext(this.injector, () => pipe.transform(value, ...rest));
    kept = { args, pipe, value: result };
    this.pipes.set(at, kept);
    return result;
  }
  /** The latest value of a stream; `undefined` until there is one. */
  first(at: string, source: any): any {
    if (!isObservable(source) && !(source && typeof source.then === 'function')) return source;
    this.async(at, source);
    return this.streams.get(at)?.seen ? this.streams.get(at)!.value : undefined;
  }
  /** The `async` pipe: the last value of an observable or promise. */
  async(at: string, source: any): any {
    const kept = this.streams.get(at);
    if (kept && kept.source === source) return kept.value;
    kept?.stop?.();
    const now: Cached = { source, value: null };
    this.streams.set(at, now);
    const take = (value: unknown) => {
      if (this.streams.get(at) !== now || (now.seen && Object.is(now.value, value))) return;
      now.seen = true;
      now.value = value;
      markDirty();
    };
    if (isObservable(source)) {
      const sub = source.subscribe({ next: take, error: (e) => console.error(e) });
      now.stop = () => sub.unsubscribe();
    } else if (source && typeof source.then === 'function') {
      source.then(take, (e: unknown) => console.error(e));
    }
    return now.value;
  }
  destroy(): void {
    this.streams.forEach((s) => s.stop?.());
    this.streams.clear();
  }
}

/** A part that is not converted: visible and named, never silently missing. */
export function NotConverted({ what }: { what: string }) {
  return (
    <span data-not-converted={what} style={{ outline: '2px dashed #b00', color: '#b00', padding: '2px' }}>
      Not converted yet: {what}
    </span>
  );
}

interface Instance {
  component: any;
  view: View;
  injector: Injector;
  inputs: Record<string, unknown>;
  alive: number;
}

export interface NgProps {
  hosted?: boolean;
  of: any;
  parent?: View;
  inputs?: Record<string, unknown>;
  outputs?: Record<string, ($event: any) => unknown>;
  host?: ElementSpec;
  content?: ReactNode[];
  providers?: unknown[];
}

/** A literal written in a template is one object while its parts stay the same, as in Angular. */
function same(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return false;
  const proto = Object.getPrototypeOf(a);
  if (proto !== Object.getPrototypeOf(b) || (proto !== Object.prototype && proto !== Array.prototype)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => Object.is((a as any)[k], (b as any)[k]));
}

function setInputs(it: Instance, given: Record<string, unknown>, first: boolean): void {
  const def = it.component.constructor.ɵdef;
  const changes: Record<string, SimpleChange> = {};
  const bySignal: Record<string, any> = {};
  for (const key of Object.keys(it.component)) {
    const meta = it.component[key]?.ɵinput;
    if (meta) bySignal[meta.alias ?? key] = meta;
  }
  for (const [name, value] of Object.entries(given)) {
    if (!first && same(it.inputs[name], value)) continue;
    changes[name] = new SimpleChange(it.inputs[name], value, first);
    it.inputs[name] = value;
    if (bySignal[name]) bySignal[name].write(value);
    else {
      const decl = def.inputs?.[name];
      if (decl) it.component[decl.name] = decl.transform ? decl.transform(value) : value;
    }
  }
  if (Object.keys(changes).length && it.component.ngOnChanges) {
    it.component.ngOnChanges(changes);
    markDirty();
  }
}

/** The controller object: made once, its init run before the first render. */
function start(props: NgProps, above: Injector): Instance {
  const def = props.of.ɵdef;
  const injector = new Injector([...(def.providers ?? []), ...(props.providers ?? [])], above);
  const component = injector.create(props.of);
  const it: Instance = { component, view: new View(injector, def.scope && `_ngcontent-${def.scope}`), injector, inputs: {}, alive: 0 };
  setInputs(it, props.inputs ?? {}, true);
  runInInjectionContext(injector, () => component.ngOnInit?.());
  return it;
}

/** Outputs joined, then destroyed with the element. */
function useLife(it: Instance, latest?: { current: NgProps }): void {
  useEffect(() => {
    const alive = ++it.alive;
    const component = it.component;
    const def = component.constructor.ɵdef;
    const subs: { unsubscribe(): void }[] = [];
    const fields: Record<string, string> = { ...(def.outputs ?? {}) };
    for (const key of Object.keys(component)) {
      const value = component[key];
      if (value?.ɵmodel) fields[`${value.ɵinput.alias ?? key}Change`] = `${key}.ɵmodel`;
      else if (value instanceof OutputEmitter) fields[value.ɵalias ?? key] = key;
    }
    for (const [name, path] of Object.entries(fields)) {
      const source = path.endsWith('.ɵmodel') ? component[path.slice(0, -7)].ɵmodel : component[path];
      const sub = source?.subscribe((value: unknown) => {
        latest?.current.outputs?.[name]?.(value);
        markDirty();
      });
      if (sub) subs.push(sub);
    }
    return () => {
      subs.forEach((s) => s.unsubscribe());
      // Strict mode removes and adds effects again at once: destroy only if it stayed removed.
      queueMicrotask(() => {
        if (it.alive !== alive) return;
        it.view.destroy();
        component.ngOnDestroy?.();
        it.injector.destroy();
      });
    };
  }, [it]);
  useEffect(() => {
    if (it.alive === 1) it.component.ngAfterViewInit?.();
  }, [it]);
}

export function Ng(props: NgProps): ReactNode {
  return (
    <Boundary>
      <Drawn {...props} />
    </Boundary>
  );
}

/** A part that fails while it is drawn is closed: none of it stays, the rest of the app runs. */
class Boundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  override render(): ReactNode {
    return this.state.failed ? <NotConverted what="this part could not be drawn" /> : this.props.children;
  }
}

function Drawn(props: NgProps): ReactNode {
  useSyncExternalStore(subscribeRender, renderVersion);
  const context = useContext(InjectorContext);
  const above = props.parent?.injector ?? context;
  const ref = useRef<Instance | null>(null);
  const latest = useRef(props);
  latest.current = props;
  if (!props.of?.ɵdef) return <NotConverted what={String(props.of?.ɵname ?? 'component')} />;
  if (!ref.current) ref.current = start(props, above!);
  else setInputs(ref.current, props.inputs ?? {}, false);
  const it = ref.current;
  const def = props.of.ɵdef;

  useLife(it, latest);
  const Tag = String(def.selector ?? 'div').split(/[,[.:]/)[0] || 'div';
  const Host = Tag as any;
  const parentScope = props.parent?.el(props.host);
  const inside = <InjectorContext.Provider value={it.injector}>{def.view(it.component, it.view, props.content ?? [])}</InjectorContext.Provider>;
  // The root component's element is already in the page.
  if (props.hosted) return inside;
  return (
    <Host
      ref={(element: Element | null) => {
        if (!element) return undefined;
        if (def.scope) element.setAttribute(`_nghost-${def.scope}`, '');
        return parentScope?.(element);
      }}
    >
      {inside}
    </Host>
  );
}

/** The view of a component whose template is not converted. */
export function notConvertedView(what: string) {
  return function view() {
    return <NotConverted what={what} />;
  };
}

export interface DirProps {
  of: any;
  parent: View;
  inputs: Record<string, unknown>;
  template: (context: any) => ReactNode;
}

/** A structural directive of the project: its template shows only what it asks for. */
export function Dir(props: DirProps): ReactNode {
  useSyncExternalStore(subscribeRender, renderVersion);
  const ref = useRef<{ it: Instance; views: { template: TemplateRef<any>; context: any }[] } | null>(null);
  const own = useRef<TemplateRef<any>>(new TemplateRef(props.template));
  own.current.ɵdraw = props.template;
  if (!ref.current) {
    const views: { template: TemplateRef<any>; context: any }[] = [];
    const container = new ViewContainerRef(views);
    const providers = [
      { provide: TemplateRef, useValue: own.current },
      { provide: ViewContainerRef, useValue: container },
    ];
    ref.current = { views, it: start({ of: props.of, inputs: props.inputs, providers }, props.parent.injector) };
  } else setInputs(ref.current.it, props.inputs, false);
  const { it, views } = ref.current;
  useLife(it);
  // Each view made is its own: one that replaces another gets new elements.
  return views.map((view) => <Fragment key={it.view.id(view)}>{view.template.ɵdraw(view.context)}</Fragment>);
}
