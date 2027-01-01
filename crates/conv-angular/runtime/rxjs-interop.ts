/* eslint-disable @typescript-eslint/no-explicit-any */
import { Observable, takeUntil } from 'rxjs';
import { DestroyRef, inject, signal, type Signal } from './core';

export function takeUntilDestroyed<T>(ref?: DestroyRef) {
  const at = ref ?? inject(DestroyRef);
  return takeUntil<T>(new Observable<void>((to) => at.onDestroy(() => to.next())));
}
export function toSignal<T>(source: Observable<T>, options?: { initialValue?: T }): Signal<T | undefined> {
  const value = signal<T | undefined>(options?.initialValue);
  const sub = source.subscribe((v) => value.set(v));
  inject(DestroyRef).onDestroy(() => sub.unsubscribe());
  return value.asReadonly();
}
