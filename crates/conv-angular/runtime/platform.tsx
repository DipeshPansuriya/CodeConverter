// Starts the app: providers, initializers, the router and the root component.
/* eslint-disable @typescript-eslint/no-explicit-any */
import { createRoot } from 'react-dom/client';
import { isObservable, firstValueFrom, defaultIfEmpty } from 'rxjs';
import { APP_INITIALIZER_ɵ, Injector, SecurityContext, runInInjectionContext, ɵdefine, type ApplicationConfig } from './core';
import { sanitizeHtml } from './html';
import { sanitizeUrl } from './sanitize';
import { Router } from './router';
import { InjectorContext, Ng } from './view';

export function bootstrapApplication(root: any, config: ApplicationConfig = { providers: [] }): Promise<void> {
  return start(root, config).catch((error: unknown) => {
    // Nothing that could not be started is shown half working.
    document.body.textContent = String(error instanceof Error ? error.message : error);
    throw error;
  });
}

async function start(root: any, config: ApplicationConfig): Promise<void> {
  const injector = new Injector(config.providers);
  const waits = injector
    .get<(() => unknown)[]>(APP_INITIALIZER_ɵ, [])
    .map((run) => runInInjectionContext(injector, run))
    .map((r) => (isObservable(r) ? firstValueFrom(r.pipe(defaultIfEmpty(undefined))) : r));
  await Promise.all(waits);
  injector.get(Router).start(injector);
  const selector = String(root.ɵdef?.selector ?? 'app-root');
  const host = document.querySelector(selector) ?? document.body.appendChild(document.createElement(selector));
  if (root.ɵdef?.scope) host.setAttribute(`_nghost-${root.ɵdef.scope}`, '');
  createRoot(host).render(
    <InjectorContext.Provider value={injector}>
      <Root of={root} />
    </InjectorContext.Provider>,
  );
}

/** Cleaning only: nothing can be marked as trusted. */
export class DomSanitizer {
  sanitize(context: SecurityContext, value: unknown): string | null {
    if (value === null || value === undefined) return null;
    if (context === SecurityContext.HTML) return sanitizeHtml(String(value));
    if (context === SecurityContext.URL) return sanitizeUrl(String(value));
    if (context === SecurityContext.NONE) return String(value);
    throw new Error('A value of this kind needs to be trusted, which is not converted');
  }
}
ɵdefine(DomSanitizer, { kind: 'injectable', providedIn: 'root' });

// The host element of the root is already in the page.
function Root({ of }: { of: any }) {
  return <Ng of={of} hosted />;
}
