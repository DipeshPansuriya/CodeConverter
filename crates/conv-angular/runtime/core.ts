// The part of @angular/core the converted classes use. Written for CodeConverter.
/* eslint-disable @typescript-eslint/no-explicit-any */
import { Subject, type Subscription } from 'rxjs';

// ---- change detection: any change asks for one new render ----
let version = 0;
let asked = false;
const listeners = new Set<() => void>();
export function markDirty(): void {
  version++;
  if (asked) return;
  asked = true;
  queueMicrotask(() => {
    asked = false;
    listeners.forEach((run) => run());
  });
}
export function subscribeRender(run: () => void): () => void {
  listeners.add(run);
  return () => listeners.delete(run);
}
export const renderVersion = (): number => version;

// ---- signals ----
export interface Signal<T> {
  (): T;
}
export interface WritableSignal<T> extends Signal<T> {
  set(value: T): void;
  update(change: (value: T) => T): void;
  asReadonly(): Signal<T>;
}
export function signal<T>(initial: T, options?: { equal?: (a: T, b: T) => boolean }): WritableSignal<T> {
  let value = initial;
  const same = options?.equal ?? Object.is;
  const read = (() => value) as WritableSignal<T>;
  read.set = (next: T) => {
    if (same(value, next)) return;
    value = next;
    markDirty();
  };
  read.update = (change) => read.set(change(value));
  read.asReadonly = () => () => value;
  return read;
}
/** Worked out again after any change. */
export function computed<T>(work: () => T): Signal<T> {
  let at = -1;
  let value: T;
  return () => {
    if (at !== version) {
      at = version;
      value = work();
    }
    return value;
  };
}
export function untracked<T>(work: () => T): T {
  return work();
}
/** Runs once and again after any change (Angular: only after what it reads changed). */
export function effect(work: (onCleanup: (run: () => void) => void) => void): { destroy(): void } {
  const injector = currentInjector();
  let cleanup: (() => void) | undefined;
  let stopped = false;
  const run = () => {
    if (stopped) return;
    cleanup?.();
    cleanup = undefined;
    const before = version;
    work((c) => (cleanup = c));
    at = Math.max(before, version);
  };
  let at = version;
  const off = subscribeRender(() => {
    if (at !== version) run();
  });
  queueMicrotask(run);
  const destroy = () => {
    stopped = true;
    off();
    cleanup?.();
  };
  injector.get(DestroyRef).onDestroy(destroy);
  return { destroy };
}

// ---- inputs and outputs ----
export interface InputOptions {
  alias?: string;
  transform?: (value: any) => any;
}
export interface InputSignal<T> extends Signal<T> {
  ɵinput: { alias?: string; required: boolean; write(value: unknown): void };
}
function makeInput(initial: any, options: InputOptions | undefined, required: boolean): any {
  let value = initial;
  let given = !required;
  const read = (() => {
    if (!given) throw new Error('A required input was read before it had a value');
    return value;
  }) as InputSignal<any>;
  read.ɵinput = {
    alias: options?.alias,
    required,
    write(next: unknown) {
      const now = options?.transform ? options.transform(next) : next;
      if (given && Object.is(now, value)) return;
      given = true;
      value = now;
      markDirty();
    },
  };
  return read;
}
export const input: {
  <T>(): InputSignal<T | undefined>;
  <T>(initial: T, options?: InputOptions): InputSignal<T>;
  required<T>(options?: InputOptions): InputSignal<T>;
} = Object.assign((initial?: any, options?: InputOptions) => makeInput(initial, options, false), {
  required: (options?: InputOptions) => makeInput(undefined, options, true),
}) as any;

export class EventEmitter<T = any> extends Subject<T> {
  emit(value?: T): void {
    this.next(value as T);
  }
}
export class OutputEmitter<T = void> {
  private readonly subject = new Subject<T>();
  constructor(readonly ɵalias?: string) {}
  emit(value: T): void {
    this.subject.next(value);
  }
  subscribe(next: (value: T) => void): Subscription {
    return this.subject.subscribe(next);
  }
}
export function output<T = void>(options?: { alias?: string }): OutputEmitter<T> {
  return new OutputEmitter<T>(options?.alias);
}
export interface ModelSignal<T> extends WritableSignal<T> {
  ɵmodel: OutputEmitter<T>;
  ɵinput: InputSignal<T>['ɵinput'];
}
export function model<T>(initial?: T, options?: { alias?: string }): ModelSignal<T> {
  const inner = signal(initial as T);
  const changed = new OutputEmitter<T>();
  const read = (() => inner()) as ModelSignal<T>;
  read.set = (value) => {
    inner.set(value);
    changed.emit(value);
  };
  read.update = (change) => read.set(change(inner()));
  read.asReadonly = () => () => inner();
  read.ɵmodel = changed;
  read.ɵinput = { alias: options?.alias, required: false, write: (v) => inner.set(v as T) };
  return read;
}

// ---- dependency injection ----
export class InjectionToken<T> {
  declare readonly ɵtype?: T;
  constructor(
    readonly description: string,
    readonly options?: { providedIn?: 'root'; factory?: () => T },
  ) {
    if (options?.factory) (this as any).ɵdef = { providedIn: 'root', factory: options.factory };
  }
}
export type Provider = any;

/** What `ɵdefine` puts on a class. */
export interface Definition {
  kind: 'component' | 'directive' | 'pipe' | 'injectable';
  providedIn?: string;
  deps?: () => unknown[];
  factory?: () => unknown;
  providers?: Provider[];
  selector?: string;
  view?: (...args: any[]) => any;
  scope?: string;
  styles?: string;
  inputs?: Record<string, { name: string; required?: boolean; transform?: (v: any) => any }>;
  outputs?: Record<string, string>;
}
export function ɵdefine(type: any, def: Definition): void {
  Object.defineProperty(type, 'ɵdef', { value: def, configurable: true });
}
const definition = (token: any): Definition | undefined =>
  token && Object.prototype.hasOwnProperty.call(token, 'ɵdef') ? token.ɵdef : undefined;

let active: Injector | undefined;
export function currentInjector(): Injector {
  if (!active) throw new Error('inject() was called outside an injection context');
  return active;
}
export function runInInjectionContext<T>(injector: Injector, work: () => T): T {
  const before = active;
  active = injector;
  try {
    return work();
  } finally {
    active = before;
  }
}

export class Injector {
  private readonly made = new Map<unknown, unknown>();
  private readonly given = new Map<unknown, () => unknown>();
  private readonly ends: (() => void)[] = [];
  private readonly ref: DestroyRef;
  constructor(
    providers: Provider[] = [],
    readonly parent?: Injector,
  ) {
    this.ref = new DestroyRef(this.ends);
    this.add(providers);
  }
  add(providers: Provider[]): void {
    for (const p of providers.flat(9)) {
      if (!p) continue;
      if (p.ɵproviders) this.add(p.ɵproviders);
      else if (typeof p === 'function') this.given.set(p, () => this.create(p));
      else if (p.provide) {
        const make = () => {
          if ('useValue' in p) return p.useValue;
          if ('useExisting' in p) return this.get(p.useExisting);
          if (p.useClass) return this.create(p.useClass);
          return runInInjectionContext(this, () => p.useFactory(...(p.deps ?? []).map((d: any) => this.get(d))));
        };
        if (p.multi) {
          const list = (this.given.get(p.provide) as any)?.ɵmulti ?? [];
          list.push(make);
          this.given.set(p.provide, Object.assign(() => list.map((m: () => unknown) => m()), { ɵmulti: list }));
        } else this.given.set(p.provide, make);
      }
    }
  }
  get<T = any>(token: any, fallback?: T | null): T {
    if (token === DestroyRef) return this.ref as T;
    if (token === Injector) return this as unknown as T;
    // eslint-disable-next-line @typescript-eslint/no-this-alias
    let at: Injector = this;
    for (;;) {
      if (at.made.has(token)) return at.made.get(token) as T;
      const make = at.given.get(token);
      if (make) {
        const value = make();
        at.made.set(token, value);
        return value as T;
      }
      if (!at.parent) break;
      at = at.parent;
    }
    const def = definition(token);
    if (def?.providedIn) {
      const value = def.factory ? runInInjectionContext(at, def.factory) : at.create(token);
      at.made.set(token, value);
      return value as T;
    }
    if (fallback !== undefined) return fallback as T;
    throw new Error(`Nothing provides ${token?.name ?? token?.description ?? String(token)}`);
  }
  /** A new object of a class, its constructor arguments taken from this injector. */
  create(type: any): any {
    return runInInjectionContext(this, () => {
      const deps = definition(type)?.deps?.() ?? [];
      const made = new type(...deps.map((d) => this.get(d)));
      if (typeof made?.ngOnDestroy === 'function' && definition(type)?.kind === 'injectable')
        this.ref.onDestroy(() => made.ngOnDestroy());
      return made;
    });
  }
  destroy(): void {
    this.ends.splice(0).forEach((end) => end());
  }
}

export class DestroyRef {
  constructor(private readonly ends: (() => void)[]) {}
  onDestroy(run: () => void): () => void {
    this.ends.push(run);
    return () => {
      const i = this.ends.indexOf(run);
      if (i >= 0) this.ends.splice(i, 1);
    };
  }
}

/** What asking for a class or a token gives. */
export type Made<K> = K extends InjectionToken<infer T> ? T : K extends abstract new (...args: any[]) => infer T ? T : K extends { prototype: infer P } ? P : any;
export function inject<K>(token: K, options?: { optional?: boolean }): Made<K> {
  return currentInjector().get<any>(token, options?.optional ? null : undefined);
}

/** An `<ng-template>`: drawn only where something asks for it. */
export class TemplateRef<C = any> {
  constructor(public ɵdraw: (context: C) => any) {}
}
export interface EmbeddedViewRef<C = any> {
  context: C;
  destroy(): void;
}
export class ViewContainerRef {
  constructor(private readonly views: { template: TemplateRef<any>; context: any }[]) {}
  get length(): number {
    return this.views.length;
  }
  createEmbeddedView<C>(template: TemplateRef<C>, context?: C): EmbeddedViewRef<C> {
    const view = { template: template as TemplateRef<any>, context: context ?? ({} as C) };
    this.views.push(view);
    markDirty();
    return {
      context: view.context,
      destroy: () => {
        const at = this.views.indexOf(view);
        if (at >= 0) this.views.splice(at, 1);
        markDirty();
      },
    };
  }
  clear(): void {
    this.views.length = 0;
    markDirty();
  }
}
export enum SecurityContext {
  NONE = 0,
  HTML = 1,
  STYLE = 2,
  SCRIPT = 3,
  URL = 4,
  RESOURCE_URL = 5,
}

export class ChangeDetectorRef {
  markForCheck(): void {
    markDirty();
  }
  detectChanges(): void {
    markDirty();
  }
}
ɵdefine(ChangeDetectorRef, { kind: 'injectable', providedIn: 'root' });

export class SimpleChange {
  constructor(
    public previousValue: any,
    public currentValue: any,
    public firstChange: boolean,
  ) {}
}
export type SimpleChanges = Record<string, SimpleChange>;
export interface OnInit {
  ngOnInit(): void;
}
export interface OnDestroy {
  ngOnDestroy(): void;
}
export interface OnChanges {
  ngOnChanges(changes: SimpleChanges): void;
}
export interface AfterViewInit {
  ngAfterViewInit(): void;
}
export interface PipeTransform {
  transform(value: any, ...args: any[]): any;
}
export interface ApplicationConfig {
  providers: Provider[];
}

export const APP_INITIALIZER_ɵ = new InjectionToken<(() => unknown)[]>('app initializers');
export function provideAppInitializer(run: () => unknown): Provider {
  return { provide: APP_INITIALIZER_ɵ, useValue: run, multi: true };
}
export function provideZonelessChangeDetection(): Provider {
  return [];
}
export function provideZoneChangeDetection(_options?: unknown): Provider {
  return [];
}
export enum ChangeDetectionStrategy {
  OnPush = 0,
  Default = 1,
  Eager = 2,
}
export enum ViewEncapsulation {
  Emulated = 0,
  None = 2,
  ShadowDom = 3,
}

// Decorators are taken out by the converter; the names stay importable.
export const Component: any = undefined;
export const Directive: any = undefined;
export const Injectable: any = undefined;
export const Pipe: any = undefined;
export const Input: any = undefined;
export const Output: any = undefined;
export const Inject: any = undefined;
export const NgModule: any = undefined;
