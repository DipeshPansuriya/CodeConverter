// The part of @angular/router the app uses. A guard is run as written; a route
// whose guard cannot be run stays closed.
/* eslint-disable @typescript-eslint/no-explicit-any */
import { useContext, useSyncExternalStore, type ReactNode } from 'react';
import { BehaviorSubject, Subject, firstValueFrom, isObservable } from 'rxjs';
import { Injector, InjectionToken, markDirty, renderVersion, runInInjectionContext, subscribeRender, ɵdefine } from './core';
import { isStub } from './stub';
import { InjectorContext, Ng, NotConverted, type View } from './view';

export interface Route {
  path?: string;
  pathMatch?: string;
  component?: any;
  loadComponent?: () => any;
  children?: Route[];
  loadChildren?: () => any;
  redirectTo?: any;
  canActivate?: any[];
  canActivateChild?: any[];
  canMatch?: any[];
  canLoad?: any[];
  canDeactivate?: any[];
  data?: Record<string, unknown>;
  resolve?: Record<string, any>;
  providers?: unknown[];
  title?: unknown;
  /** Put there by the converter: the page stays closed, and why. */
  ɵclosed?: string;
}
export type Routes = Route[];
export type Params = { [key: string]: any };

export class UrlTree {
  constructor(readonly url: string) {}
  toString(): string {
    return this.url;
  }
}

export interface ParamMap {
  get(name: string): string | null;
  has(name: string): boolean;
  keys: string[];
}
const paramMap = (p: Params): ParamMap => ({ get: (n) => p[n] ?? null, has: (n) => n in p, keys: Object.keys(p) });

export class ActivatedRouteSnapshot {
  constructor(
    public params: Params,
    public queryParams: Params,
    public data: Record<string, unknown>,
    public url: { path: string }[],
    public routeConfig: Route | null,
  ) {}
  get paramMap(): ParamMap {
    return paramMap(this.params);
  }
  get queryParamMap(): ParamMap {
    return paramMap(this.queryParams);
  }
}

export class ActivatedRoute {
  readonly params: BehaviorSubject<Params>;
  readonly queryParams: BehaviorSubject<Params>;
  readonly data: BehaviorSubject<Record<string, unknown>>;
  readonly url: BehaviorSubject<{ path: string }[]>;
  readonly paramMap: BehaviorSubject<ParamMap>;
  readonly queryParamMap: BehaviorSubject<ParamMap>;
  parent: ActivatedRoute | null = null;
  constructor(public snapshot: ActivatedRouteSnapshot) {
    this.params = new BehaviorSubject(snapshot.params);
    this.queryParams = new BehaviorSubject(snapshot.queryParams);
    this.data = new BehaviorSubject(snapshot.data);
    this.url = new BehaviorSubject(snapshot.url);
    this.paramMap = new BehaviorSubject(snapshot.paramMap);
    this.queryParamMap = new BehaviorSubject(snapshot.queryParamMap);
  }
  update(next: ActivatedRouteSnapshot): void {
    const before = JSON.stringify(this.snapshot);
    this.snapshot = next;
    if (before === JSON.stringify(next)) return;
    this.params.next(next.params);
    this.queryParams.next(next.queryParams);
    this.data.next(next.data);
    this.url.next(next.url);
    this.paramMap.next(next.paramMap);
    this.queryParamMap.next(next.queryParamMap);
  }
}

/** One level of the page shown. */
interface Level {
  route: Route;
  component?: any;
  closed?: string;
  activated: ActivatedRoute;
  injector: Injector;
}

export const ROUTES = new InjectionToken<Routes>('routes');

class NavigationEnd {
  constructor(readonly url: string) {}
}

export interface NavigationExtras {
  queryParams?: Record<string, unknown>;
  replaceUrl?: boolean;
  relativeTo?: ActivatedRoute;
  fragment?: string;
}

export class Router {
  readonly events = new Subject<any>();
  levels: Level[] = [];
  url = '/';
  /** Whether any navigation has ended. */
  navigated = false;
  private turn = 0;
  private readonly loaded = new WeakMap<Route, Routes>();
  private injector!: Injector;

  start(injector: Injector): void {
    this.injector = injector;
    window.addEventListener('popstate', () => void this.go(here(), true));
    void this.go(here(), true);
  }

  createUrlTree(commands: unknown[], extras: NavigationExtras = {}): UrlTree {
    let base: string[] = [];
    const first = String(commands[0] ?? '');
    if (extras.relativeTo && !first.startsWith('/')) base = segmentsOf(extras.relativeTo);
    const parts = [...base];
    commands.forEach((c) => {
      for (const part of String(c).split('/')) {
        if (part === '..') parts.pop();
        else if (part && part !== '.') parts.push(encodeURIComponent(part));
      }
    });
    const query = new URLSearchParams();
    for (const [k, v] of Object.entries(extras.queryParams ?? {})) if (v !== null && v !== undefined) query.set(k, String(v));
    const q = query.toString();
    return new UrlTree(`/${parts.join('/')}${q ? `?${q}` : ''}${extras.fragment ? `#${extras.fragment}` : ''}`);
  }
  navigate(commands: unknown[], extras: NavigationExtras = {}): Promise<boolean> {
    return this.go(this.createUrlTree(commands, extras).url, extras.replaceUrl === true);
  }
  navigateByUrl(url: string | UrlTree, extras: NavigationExtras = {}): Promise<boolean> {
    return this.go(String(url), extras.replaceUrl === true);
  }

  private async go(url: string, replace: boolean, redirects = 0): Promise<boolean> {
    const turn = ++this.turn;
    const parsed = new URL(url, window.location.origin);
    const segments = parsed.pathname.split('/').filter(Boolean).map(decodeURIComponent);
    const query: Params = Object.fromEntries(parsed.searchParams);
    const routes = this.injector.get<Routes>(ROUTES, []);
    const matched = await this.match(routes, segments, {}, this.injector);
    // Angular: the empty address needs no route.
    const found = matched === null && !segments.length ? [] : matched;
    if (turn !== this.turn) return false;
    if (found instanceof UrlTree) {
      if (redirects > 10) return false;
      return this.go(found.url, true, redirects + 1);
    }
    if (!found) {
      // As Angular: a refused or unknown address leaves the page and the address as they were.
      if (this.url !== here()) window.history.replaceState(null, '', this.url);
      if (found === null) console.error(`Cannot match any routes. URL: ${parsed.pathname}`);
      return false;
    }
    // All guards of the whole path have answered: only now is data fetched.
    for (const [i, level] of found.entries()) {
      if (level.closed) continue;
      const snapshot = new ActivatedRouteSnapshot(level.params, query, { ...level.route.data }, level.used.map((path) => ({ path })), level.route);
      for (const [name, resolver] of Object.entries(level.route.resolve ?? {})) {
        const answer = await run(resolver, 'resolve', level.injector, [snapshot, { url: parsed.pathname }]);
        if (answer === 'not converted') {
          level.closed = 'its resolver is not converted';
          found.length = i + 1;
          break;
        }
        level.resolved[name] = answer;
      }
      if (turn !== this.turn) return false;
    }
    const next: Level[] = [];
    let parent: ActivatedRoute | null = null;
    // As Angular: a level is kept while it and every level above show the same route.
    let kept = true;
    for (const [i, level] of found.entries()) {
      const snapshot = new ActivatedRouteSnapshot(level.params, query, { ...level.route.data, ...level.resolved }, level.used.map((path) => ({ path })), level.route);
      const old = this.levels[i];
      const same: boolean = (kept = kept && old?.route === level.route);
      const activated = same ? old!.activated : new ActivatedRoute(snapshot);
      if (same) activated.update(snapshot);
      activated.parent = parent;
      parent = activated;
      const injector = same ? old!.injector : new Injector([...(level.route.providers ?? []), { provide: ActivatedRoute, useValue: activated }], level.injector);
      next.push({ route: level.route, component: level.component, closed: level.closed, activated, injector });
    }
    this.levels = next;
    this.navigated = true;
    this.url = parsed.pathname + parsed.search + parsed.hash;
    if (this.url !== here()) window.history[replace ? 'replaceState' : 'pushState'](null, '', this.url);
    this.events.next(new NavigationEnd(this.url));
    markDirty();
    return true;
  }

  /** The levels that show these segments; a UrlTree to redirect; false to stay; null if none. */
  private async match(routes: Routes, segments: string[], params: Params, injector: Injector): Promise<Found[] | UrlTree | false | null> {
    for (const route of routes) {
      const path = route.path ?? '';
      const own: Params = {};
      let used: string[] = [];
      if (path !== '**') {
        const parts = path.split('/').filter(Boolean);
        if (parts.length > segments.length) continue;
        if (!parts.every((p, i) => (p.startsWith(':') ? ((own[p.slice(1)] = segments[i]!), true) : p === segments[i]))) continue;
        used = segments.slice(0, parts.length);
        if (route.pathMatch === 'full' && parts.length !== segments.length) continue;
      } else used = segments;
      const rest = segments.slice(used.length);
      const leaf = !route.children && !route.loadChildren;
      if (leaf && rest.length) continue;
      const all = { ...params, ...own };
      const level: Found = { route, params: all, used, injector, resolved: {} };
      const closed = unsafe(route);
      if (closed) return [{ ...level, closed }];
      if (route.redirectTo !== undefined) {
        const to = typeof route.redirectTo === 'string' ? route.redirectTo : null;
        if (to === null) return [{ ...level, closed: 'a redirect made by a function' }];
        return new UrlTree(to.startsWith('/') ? to : `/${[...segments.slice(0, 0), to].join('/')}`);
      }
      for (const guard of [...(route.canMatch ?? []), ...(route.canLoad ?? [])]) {
        const answer = await run(guard, 'canMatch', injector, [route, used.map((p) => ({ path: p }))]);
        if (answer instanceof UrlTree) return answer;
        if (answer === 'not converted') return [{ ...level, closed: 'its guard is not converted' }];
        if (answer !== true) return false;
      }
      const snapshot = new ActivatedRouteSnapshot(all, {}, { ...route.data }, used.map((p) => ({ path: p })), route);
      for (const guard of route.canActivate ?? []) {
        const answer = await run(guard, 'canActivate', injector, [snapshot, { url: `/${segments.join('/')}` }]);
        if (answer instanceof UrlTree) return answer;
        if (answer === 'not converted') return [{ ...level, closed: 'its guard is not converted' }];
        if (answer !== true) return false;
      }
      try {
        level.component = route.component ?? (route.loadComponent && pick(await route.loadComponent()));
      } catch (error) {
        console.error(error);
        return [{ ...level, closed: 'its page could not be loaded' }];
      }
      if (leaf) return [level];
      // Loaded once, as Angular does: the routes stay the same objects.
      let children = route.children ?? this.loaded.get(route);
      if (!children && route.loadChildren) {
        const loaded = pick(await runInInjectionContext(injector, () => route.loadChildren!()));
        if (!Array.isArray(loaded)) return [{ ...level, closed: 'its child routes are not converted' }];
        children = loaded;
        this.loaded.set(route, loaded);
      }
      // A guard for the children holds for every page below this one.
      for (const guard of route.canActivateChild ?? []) {
        const answer = await run(guard, 'canActivateChild', injector, [snapshot, { url: `/${segments.join('/')}` }]);
        if (answer instanceof UrlTree) return answer;
        if (answer === 'not converted') return [{ ...level, closed: 'its guard is not converted' }];
        if (answer !== true) return false;
      }
      const below = await this.match(children!, rest, all, injector);
      if (below === null) continue;
      if (below === false || below instanceof UrlTree) return below;
      return [level, ...below];
    }
    return null;
  }
}
ɵdefine(Router, { kind: 'injectable', providedIn: 'root' });

interface Found {
  route: Route;
  params: Params;
  used: string[];
  injector: Injector;
  resolved: Record<string, unknown>;
  component?: any;
  closed?: string;
}

const KNOWN = new Set(['path', 'pathMatch', 'component', 'loadComponent', 'children', 'loadChildren', 'redirectTo', 'canActivate', 'canActivateChild', 'canMatch', 'canLoad', 'data', 'resolve', 'providers', 'title']);

/** Anything this router does not enforce keeps the page closed. */
function unsafe(route: any): string | undefined {
  if (isStub(route)) return 'the route is not converted';
  if (route.ɵclosed !== undefined) return String(route.ɵclosed);
  const other = Object.keys(route).find((k) => !KNOWN.has(k));
  if (other) return `"${other}" of the route is not supported`;
  for (const key of ['canActivate', 'canActivateChild', 'canMatch', 'canLoad'])
    if (route[key] !== undefined && !Array.isArray(route[key])) return 'its guard list is not converted';
  return undefined;
}

async function run(guard: any, method: string, injector: Injector, args: unknown[]): Promise<any> {
  if (isStub(guard)) return 'not converted';
  try {
    let answer: any;
    if (typeof guard === 'function' && guard.prototype?.[method]) {
      const made: any = injector.get(guard);
      answer = made[method](...args);
    } else if (guard?.ɵdef) {
      answer = (injector.get(guard) as any)[method](...args);
    } else if (typeof guard === 'function') {
      answer = runInInjectionContext(injector, () => guard(...args));
    } else return 'not converted';
    if (isObservable(answer)) answer = await firstValueFrom(answer);
    return await answer;
  } catch (error) {
    console.error(error);
    return 'not converted';
  }
}

const pick = (module: any): any => (module && typeof module === 'object' && 'default' in module ? module.default : module);
const here = (): string => window.location.pathname + window.location.search + window.location.hash;
const segmentsOf = (route: ActivatedRoute): string[] => {
  const above = route.parent ? segmentsOf(route.parent) : [];
  return [...above, ...route.snapshot.url.map((u) => u.path)];
};

export function linkTo(element: any, injector: Injector, link: unknown, queryParams?: Record<string, unknown>, fragment?: string): () => void {
  const router: Router = injector.get(Router);
  const relativeTo = injector.get<ActivatedRoute | null>(ActivatedRoute, null) ?? undefined;
  const tree = router.createUrlTree(Array.isArray(link) ? link : [link], { queryParams, fragment, relativeTo });
  const anchor = element.tagName === 'A';
  if (anchor) element.setAttribute('href', tree.url);
  const click = (event: MouseEvent) => {
    if (anchor && (event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || (element.target && element.target !== '_self'))) return;
    event.preventDefault();
    void router.navigateByUrl(tree);
  };
  element.addEventListener('click', click);
  return () => element.removeEventListener('click', click);
}

const parts = (url: string): [string, URLSearchParams] => {
  const read = new URL(url, window.location.origin);
  return [read.pathname, read.searchParams];
};

export function isActive(element: Element, injector: Injector, exact: boolean): boolean {
  const router: Router = injector.get(Router);
  if (!router.navigated) return false;
  const links = element.hasAttribute('href') ? [element] : Array.from(element.querySelectorAll('a[href]'));
  const [now, query] = parts(router.url);
  return links.some((a) => {
    const [to, wanted] = parts(a.getAttribute('href')!);
    // As Angular: exact compares path and query; otherwise the link's part is enough.
    const held = [...wanted].every(([k, v]) => query.getAll(k).includes(v));
    return exact ? now === to && held && [...query].length === [...wanted].length : held && (now === to || now.startsWith(`${to.replace(/\/$/, '')}/`));
  });
}

const made = new WeakMap<ActivatedRoute, number>();
let count = 0;
/** One key for one activation: another route gets a new component, also of the same class. */
function levelKey(activated: ActivatedRoute): number {
  return made.get(activated) ?? (made.set(activated, ++count), count);
}

/** The page of the next level of the address. */
export function RouterOutlet({ parent }: { parent?: View }): ReactNode {
  useSyncExternalStore(subscribeRender, renderVersion);
  const above = useContext(InjectorContext) ?? parent!.injector;
  const router: Router = above.get(Router);
  const from = above.get<ActivatedRoute | null>(ActivatedRoute, null);
  let at = from ? router.levels.findIndex((l) => l.activated === from) + 1 : 0;
  while (router.levels[at] && !router.levels[at]!.component && !router.levels[at]!.closed) at++;
  const level = router.levels[at];
  return (
    <>
      <router-outlet />
      {level?.closed ? (
        <NotConverted what={`this page is closed, ${level.closed}`} />
      ) : level ? (
        <InjectorContext.Provider key={levelKey(level.activated)} value={level.injector}>
          <Ng of={level.component} />
        </InjectorContext.Provider>
      ) : null}
    </>
  );
}

export function provideRouter(routes: Routes, ..._features: unknown[]): unknown {
  return { provide: ROUTES, useValue: routes };
}

// Template directives are converted; the names stay importable.
export const RouterLink: any = undefined;
export const RouterLinkActive: any = undefined;
export const RouterModule: any = undefined;
