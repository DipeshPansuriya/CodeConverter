// The part of @angular/common/http the app uses: cold requests, the same error
// shape, interceptors in their order, the XSRF header.
/* eslint-disable @typescript-eslint/no-explicit-any */
import { Observable } from 'rxjs';
import { InjectionToken, currentInjector, runInInjectionContext, ɵdefine } from './core';
import { isStub } from './stub';

export class HttpParams {
  private readonly list: URLSearchParams;
  constructor(options?: { fromObject?: Record<string, any>; fromString?: string } | URLSearchParams) {
    if (options instanceof URLSearchParams) this.list = new URLSearchParams(options);
    else {
      this.list = new URLSearchParams(options?.fromString);
      for (const [k, v] of Object.entries(options?.fromObject ?? {})) for (const one of [v].flat()) this.list.append(k, String(one));
    }
  }
  private with(change: (next: URLSearchParams) => void): HttpParams {
    const next = new URLSearchParams(this.list);
    change(next);
    return new HttpParams(next);
  }
  set(name: string, value: string | number | boolean): HttpParams {
    return this.with((n) => n.set(name, String(value)));
  }
  append(name: string, value: string | number | boolean): HttpParams {
    return this.with((n) => n.append(name, String(value)));
  }
  delete(name: string): HttpParams {
    return this.with((n) => n.delete(name));
  }
  get(name: string): string | null {
    return this.list.get(name);
  }
  has(name: string): boolean {
    return this.list.has(name);
  }
  keys(): string[] {
    return [...new Set(this.list.keys())];
  }
  toString(): string {
    return this.list.toString();
  }
}

export class HttpHeaders {
  private readonly list: Headers;
  constructor(init?: Record<string, string> | Headers) {
    this.list = new Headers(init);
  }
  set(name: string, value: string): HttpHeaders {
    const next = new Headers(this.list);
    next.set(name, value);
    return new HttpHeaders(next);
  }
  append(name: string, value: string): HttpHeaders {
    const next = new Headers(this.list);
    next.append(name, value);
    return new HttpHeaders(next);
  }
  get(name: string): string | null {
    return this.list.get(name);
  }
  has(name: string): boolean {
    return this.list.has(name);
  }
  toHeaders(): Headers {
    return new Headers(this.list);
  }
}

export class HttpErrorResponse {
  readonly ok = false;
  readonly name = 'HttpErrorResponse';
  readonly message: string;
  constructor(
    readonly error: any,
    readonly status: number,
    readonly statusText: string,
    readonly url: string,
    readonly headers = new HttpHeaders(),
  ) {
    this.message = `Http failure response for ${url}: ${status} ${statusText}`;
  }
}

export class HttpResponse<T = any> {
  readonly ok = true;
  constructor(
    readonly body: T | null,
    readonly status: number,
    readonly statusText: string,
    readonly url: string,
    readonly headers: HttpHeaders,
  ) {}
}
export type HttpEvent<T = any> = HttpResponse<T>;

export class HttpRequest<T = any> {
  constructor(
    readonly method: string,
    readonly url: string,
    readonly body: T | null,
    readonly headers: HttpHeaders,
    readonly params: HttpParams,
    readonly withCredentials: boolean,
    readonly responseType: string,
  ) {}
  get urlWithParams(): string {
    const q = this.params.toString();
    return q ? `${this.url}${this.url.includes('?') ? '&' : '?'}${q}` : this.url;
  }
  clone(change: { url?: string; method?: string; body?: T | null; headers?: HttpHeaders; params?: HttpParams; setHeaders?: Record<string, string>; setParams?: Record<string, string>; withCredentials?: boolean } = {}): HttpRequest<T> {
    let headers = change.headers ?? this.headers;
    for (const [k, v] of Object.entries(change.setHeaders ?? {})) headers = headers.set(k, v);
    let params = change.params ?? this.params;
    for (const [k, v] of Object.entries(change.setParams ?? {})) params = params.set(k, v);
    return new HttpRequest(change.method ?? this.method, change.url ?? this.url, change.body !== undefined ? change.body : this.body, headers, params, change.withCredentials ?? this.withCredentials, this.responseType);
  }
}

export type HttpHandlerFn = (request: HttpRequest<any>) => Observable<HttpEvent<any>>;
export type HttpInterceptorFn = (request: HttpRequest<any>, next: HttpHandlerFn) => Observable<HttpEvent<any>>;

const INTERCEPTORS = new InjectionToken<any[]>('http interceptors');
export function withInterceptors(list: HttpInterceptorFn[]): unknown {
  return list.map((use) => ({ provide: INTERCEPTORS, useValue: use, multi: true }));
}
export function withFetch(): unknown {
  return [];
}
export function provideHttpClient(...features: unknown[]): unknown {
  return features;
}

function xsrf(request: HttpRequest): HttpRequest {
  if (['GET', 'HEAD'].includes(request.method) || request.headers.has('X-XSRF-TOKEN')) return request;
  if (new URL(request.url, window.location.href).origin !== window.location.origin) return request;
  const found = document.cookie.split('; ').find((c) => c.startsWith('XSRF-TOKEN='));
  if (!found) return request;
  return request.clone({ setHeaders: { 'X-XSRF-TOKEN': decodeURIComponent(found.slice('XSRF-TOKEN='.length)) } });
}

function send(request: HttpRequest): Observable<HttpResponse> {
  return new Observable((to) => {
    const stop = new AbortController();
    const headers = request.headers.toHeaders();
    let body: BodyInit | undefined;
    const given: unknown = request.body;
    if (given !== null && given !== undefined) {
      if (typeof given === 'string' || given instanceof FormData || given instanceof Blob || given instanceof URLSearchParams) body = given;
      else {
        body = JSON.stringify(given);
        if (!headers.has('Content-Type')) headers.set('Content-Type', 'application/json');
      }
    }
    if (!headers.has('Accept')) headers.set('Accept', 'application/json, text/plain, */*');
    const url = request.urlWithParams;
    fetch(url, { method: request.method, headers, body, signal: stop.signal, credentials: request.withCredentials ? 'include' : 'same-origin' })
      .then(async (answer) => {
        const out = new HttpHeaders(answer.headers);
        let data: any = request.responseType === 'blob' ? await answer.blob() : await answer.text();
        if (request.responseType === 'json') {
          if (data === '') data = null;
          else
            try {
              data = JSON.parse(data);
            } catch (e) {
              if (answer.ok) return to.error(new HttpErrorResponse({ error: e, text: data }, answer.status, answer.statusText, url, out));
            }
        }
        if (!answer.ok) return to.error(new HttpErrorResponse(data, answer.status, answer.statusText, url, out));
        to.next(new HttpResponse(data, answer.status, answer.statusText, url, out));
        to.complete();
      })
      .catch((error) => to.error(new HttpErrorResponse(error, 0, 'Unknown Error', url)));
    return () => stop.abort();
  });
}

interface Options {
  headers?: HttpHeaders | Record<string, string>;
  params?: HttpParams | Record<string, any>;
  withCredentials?: boolean;
  responseType?: string;
  observe?: string;
  body?: unknown;
}

export class HttpClient {
  private readonly injector = currentInjector();
  request<T = any>(method: string, url: string, options: Options = {}): Observable<T> {
    const headers = options.headers instanceof HttpHeaders ? options.headers : new HttpHeaders(options.headers);
    const params = options.params instanceof HttpParams ? options.params : new HttpParams({ fromObject: options.params });
    const first = new HttpRequest(method.toUpperCase(), url, options.body ?? null, headers, params, options.withCredentials === true, options.responseType ?? 'json');
    return new Observable<any>((to) => {
      const list = this.injector.get<any[]>(INTERCEPTORS, []);
      // An interceptor that is not converted stops the request: it is never skipped.
      let next: HttpHandlerFn = (r) => send(xsrf(r));
      for (const use of [...list].reverse()) {
        const after = next;
        next = (r) => {
          if (isStub(use) || typeof use !== 'function') throw new Error('An interceptor is not converted: the request is not sent');
          return runInInjectionContext(this.injector, () => use(r, after));
        };
      }
      return next(first).subscribe({
        next: (answer) => to.next(options.observe === 'response' ? answer : answer.body),
        error: (e) => to.error(e),
        complete: () => to.complete(),
      });
    });
  }
  get<T = any>(url: string, options?: Options): Observable<T> {
    return this.request<T>('GET', url, options);
  }
  delete<T = any>(url: string, options?: Options): Observable<T> {
    return this.request<T>('DELETE', url, options);
  }
  head<T = any>(url: string, options?: Options): Observable<T> {
    return this.request<T>('HEAD', url, options);
  }
  options<T = any>(url: string, options?: Options): Observable<T> {
    return this.request<T>('OPTIONS', url, options);
  }
  post<T = any>(url: string, body: unknown, options?: Options): Observable<T> {
    return this.request<T>('POST', url, { ...options, body });
  }
  put<T = any>(url: string, body: unknown, options?: Options): Observable<T> {
    return this.request<T>('PUT', url, { ...options, body });
  }
  patch<T = any>(url: string, body: unknown, options?: Options): Observable<T> {
    return this.request<T>('PATCH', url, { ...options, body });
  }
}
ɵdefine(HttpClient, { kind: 'injectable', providedIn: 'root' });
export const HttpClientModule: any = undefined;
