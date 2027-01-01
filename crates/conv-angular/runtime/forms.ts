// The part of @angular/forms the app uses. A disabled control keeps its value and
// skips its rules, as in Angular.
/* eslint-disable @typescript-eslint/no-explicit-any */
import { Subject } from 'rxjs';
import { markDirty } from './core';

export type ValidationErrors = Record<string, unknown>;
export type ValidatorFn = (control: AbstractControl) => ValidationErrors | null;
const empty = (v: unknown) => v === null || v === undefined || ((typeof v === 'string' || Array.isArray(v)) && v.length === 0);
const EMAIL = /^(?=.{1,254}$)(?=.{1,64}@)[a-zA-Z0-9!#$%&'*+/=?^_`{|}~-]+(?:\.[a-zA-Z0-9!#$%&'*+/=?^_`{|}~-]+)*@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$/;

export class Validators {
  static required: ValidatorFn = (c) => (empty(c.value) ? { required: true } : null);
  static requiredTrue: ValidatorFn = (c) => (c.value === true ? null : { required: true });
  static email: ValidatorFn = (c) => (empty(c.value) || EMAIL.test(c.value) ? null : { email: true });
  static minLength(min: number): ValidatorFn {
    return (c) => (empty(c.value) || c.value.length >= min ? null : { minlength: { requiredLength: min, actualLength: c.value.length } });
  }
  static maxLength(max: number): ValidatorFn {
    return (c) => (c.value?.length > max ? { maxlength: { requiredLength: max, actualLength: c.value.length } } : null);
  }
  static min(min: number): ValidatorFn {
    return (c) => (!empty(c.value) && Number(c.value) < min ? { min: { min, actual: c.value } } : null);
  }
  static max(max: number): ValidatorFn {
    return (c) => (!empty(c.value) && Number(c.value) > max ? { max: { max, actual: c.value } } : null);
  }
  static pattern(pattern: string | RegExp): ValidatorFn {
    const test = typeof pattern === 'string' ? new RegExp(`^${pattern}$`) : pattern;
    return (c) => (empty(c.value) || test.test(c.value) ? null : { pattern: { requiredPattern: String(test), actualValue: c.value } });
  }
}

export abstract class AbstractControl<T = any> {
  readonly valueChanges = new Subject<any>();
  touched = false;
  dirty = false;
  disabled = false;
  errors: ValidationErrors | null = null;
  parent?: AbstractControl;
  protected rules: ValidatorFn[] = [];
  abstract get value(): T;
  abstract get children(): AbstractControl[];
  get enabled(): boolean {
    return !this.disabled;
  }
  get valid(): boolean {
    return this.disabled || (!this.errors && this.children.every((c) => c.valid));
  }
  get invalid(): boolean {
    return !this.disabled && !this.valid;
  }
  get pristine(): boolean {
    return !this.dirty;
  }
  get untouched(): boolean {
    return !this.touched;
  }
  updateValueAndValidity(emit = true): void {
    const found = this.disabled ? [] : this.rules.map((r) => r(this)).filter(Boolean);
    this.errors = found.length ? Object.assign({}, ...found) : null;
    if (emit) this.valueChanges.next(this.value);
    this.parent?.updateValueAndValidity(emit);
    markDirty();
  }
  hasError(name: string): boolean {
    return !!this.errors?.[name];
  }
  setValidators(rules: ValidatorFn | ValidatorFn[] | null): void {
    this.rules = [rules ?? []].flat();
  }
  disable(): void {
    this.disabled = true;
    this.children.forEach((c) => c.disable());
    this.updateValueAndValidity();
  }
  enable(): void {
    this.disabled = false;
    this.children.forEach((c) => c.enable());
    this.updateValueAndValidity();
  }
  markAsTouched(): void {
    this.touched = true;
    this.parent?.markAsTouched();
    markDirty();
  }
  markAllAsTouched(): void {
    this.markAsTouched();
    this.children.forEach((c) => c.markAllAsTouched());
  }
  markAsDirty(): void {
    this.dirty = true;
    this.parent?.markAsDirty();
  }
}

type Rules = ValidatorFn | ValidatorFn[] | { validators?: ValidatorFn | ValidatorFn[]; nonNullable?: boolean } | null;
const rulesOf = (r: Rules | undefined): ValidatorFn[] =>
  !r ? [] : Array.isArray(r) ? r : typeof r === 'function' ? [r] : [r.validators ?? []].flat();

export class FormControl<T = any> extends AbstractControl<T> {
  private current: T;
  private readonly initial: T;
  private readonly keep: boolean;
  constructor(value: T = null as T, rules?: Rules) {
    super();
    this.current = this.initial = value;
    this.keep = !!rules && !Array.isArray(rules) && typeof rules !== 'function' && !!rules.nonNullable;
    this.rules = rulesOf(rules);
    this.updateValueAndValidity(false);
  }
  get value(): T {
    return this.current;
  }
  get children(): AbstractControl[] {
    return [];
  }
  setValue(value: T, options?: { emitEvent?: boolean }): void {
    this.current = value;
    this.updateValueAndValidity(options?.emitEvent !== false);
  }
  patchValue(value: T, options?: { emitEvent?: boolean }): void {
    this.setValue(value, options);
  }
  reset(value?: T): void {
    this.touched = this.dirty = false;
    this.setValue(value !== undefined ? value : ((this.keep ? this.initial : null) as T));
  }
  getRawValue(): T {
    return this.current;
  }
}

export class FormGroup<T extends { [K in keyof T]: AbstractControl } = any> extends AbstractControl<any> {
  constructor(
    readonly controls: T,
    rules?: Rules,
  ) {
    super();
    this.rules = rulesOf(rules);
    this.children.forEach((c) => (c.parent = this));
    this.updateValueAndValidity(false);
  }
  get children(): AbstractControl[] {
    return Object.values(this.controls as Record<string, AbstractControl>);
  }
  private collect(all: boolean): any {
    const out: Record<string, unknown> = {};
    for (const [name, c] of Object.entries(this.controls as Record<string, AbstractControl>)) if (all || !c.disabled || this.disabled) out[name] = c instanceof FormGroup && all ? c.getRawValue() : c.value;
    return out;
  }
  get value(): any {
    return this.collect(false);
  }
  getRawValue(): any {
    return this.collect(true);
  }
  get(path: string): AbstractControl | null {
    let at: any = this;
    for (const part of path.split('.')) at = at?.controls?.[part];
    return at ?? null;
  }
  addControl(name: string, control: AbstractControl): void {
    (this.controls as Record<string, AbstractControl>)[name] = control;
    control.parent = this;
    this.updateValueAndValidity();
  }
  setValue(value: any): void {
    for (const [name, c] of Object.entries(this.controls as Record<string, AbstractControl>)) (c as any).setValue(value[name]);
  }
  patchValue(value: any, options?: { emitEvent?: boolean }): void {
    for (const [name, v] of Object.entries(value ?? {})) (this.controls as any)[name]?.patchValue(v, options);
  }
  reset(value: any = {}): void {
    this.touched = this.dirty = false;
    for (const [name, c] of Object.entries(this.controls as Record<string, AbstractControl>)) (c as any).reset(value[name]);
  }
}
export { FormGroup as UntypedFormGroup, FormControl as UntypedFormControl };

/** Joins an input, textarea or select to a control, both ways. */
export function control(to: AbstractControl | null | undefined): (element: Element) => () => void {
  return (element: any) => {
    if (!to) return () => {};
    // The classes Angular puts on a form and its fields; style sheets use them.
    const mark = () => {
      for (const [name, on] of [['valid', to.valid], ['invalid', to.invalid], ['pristine', to.pristine], ['dirty', to.dirty], ['touched', to.touched], ['untouched', to.untouched]] as const) element.classList.toggle(`ng-${name}`, on);
    };
    mark();
    if (!(to instanceof FormControl)) {
      const sent = () => element.classList.add('ng-submitted');
      element.addEventListener('submit', sent);
      return () => element.removeEventListener('submit', sent);
    }
    const box = element.type === 'checkbox';
    const show = (value: unknown) => {
      if (box) element.checked = !!value;
      else if (element.type === 'radio') element.checked = element.value === value;
      else if (element.value !== String(value ?? '')) element.value = value ?? '';
    };
    show(to.value);
    element.disabled = to.disabled;
    const sub = to.valueChanges.subscribe(show);
    const read = () => (box ? element.checked : element.type === 'number' || element.type === 'range' ? (element.value === '' ? null : Number(element.value)) : element.value);
    const change = () => {
      to.markAsDirty();
      to.setValue(read());
      mark();
    };
    const blur = () => {
      to.markAsTouched();
      mark();
    };
    const type = box || element.type === 'radio' || element.tagName === 'SELECT' ? 'change' : 'input';
    element.addEventListener(type, change);
    element.addEventListener('blur', blur);
    return () => {
      sub.unsubscribe();
      element.removeEventListener(type, change);
      element.removeEventListener('blur', blur);
    };
  };
}

export const FormsModule: any = undefined;
export const ReactiveFormsModule: any = undefined;
