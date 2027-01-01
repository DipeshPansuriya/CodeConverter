// Stands for a part that is not converted. Using it fails loudly; the router,
// the HTTP client and the views look for it and stay closed or show a label.
/* eslint-disable @typescript-eslint/no-explicit-any */
const STUB = Symbol.for('codeconverter.not-converted');
export function notConverted(name: string): any {
  const fail = (): never => {
    throw new Error(`Not converted yet: ${name}`);
  };
  return new Proxy(function () {} as any, {
    get: (_t, key) => (key === STUB ? true : key === 'ɵname' ? name : key === 'then' || key === 'ɵdef' ? undefined : fail()),
    // A spread or `Object.keys` of what is not there fails too: nothing is lost quietly.
    ownKeys: fail,
    apply: fail,
    construct: fail,
  });
}
export const isStub = (value: unknown): boolean =>
  !!value && (typeof value === 'function' || typeof value === 'object') && (value as any)[STUB] === true;
