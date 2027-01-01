// The built-in pipes a template may use, for the en-US locale.
/* eslint-disable @typescript-eslint/no-explicit-any */
const NAMED: Record<string, string> = {
  short: 'M/d/yy, h:mm a',
  medium: 'MMM d, y, h:mm:ss a',
  long: "MMMM d, y 'at' h:mm:ss a",
  shortDate: 'M/d/yy',
  mediumDate: 'MMM d, y',
  longDate: 'MMMM d, y',
  fullDate: 'EEEE, MMMM d, y',
  shortTime: 'h:mm a',
  mediumTime: 'h:mm:ss a',
};
const MONTHS = 'January February March April May June July August September October November December'.split(' ');
const DAYS = 'Sunday Monday Tuesday Wednesday Thursday Friday Saturday'.split(' ');

/** Local time, with Angular's letters; a letter not handled is said, not guessed. */
function formatDate(value: any, format: string): string {
  const d = typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value) ? new Date(`${value}T00:00`) : new Date(value);
  if (Number.isNaN(d.getTime())) throw new Error('not a date');
  const two = (n: number) => String(n).padStart(2, '0');
  let unknown = false;
  const out = (NAMED[format] ?? format).replace(/'([^']*)'|([a-zA-Z])\2*/g, (all, quoted) => {
    if (quoted !== undefined) return quoted || "'";
    const known: Record<string, () => string> = {
      y: () => String(d.getFullYear()),
      yy: () => two(d.getFullYear() % 100),
      yyyy: () => String(d.getFullYear()).padStart(4, '0'),
      M: () => String(d.getMonth() + 1),
      MM: () => two(d.getMonth() + 1),
      MMM: () => MONTHS[d.getMonth()]!.slice(0, 3),
      MMMM: () => MONTHS[d.getMonth()]!,
      d: () => String(d.getDate()),
      dd: () => two(d.getDate()),
      EEE: () => DAYS[d.getDay()]!.slice(0, 3),
      EEEE: () => DAYS[d.getDay()]!,
      H: () => String(d.getHours()),
      HH: () => two(d.getHours()),
      h: () => String(d.getHours() % 12 || 12),
      hh: () => two(d.getHours() % 12 || 12),
      m: () => String(d.getMinutes()),
      mm: () => two(d.getMinutes()),
      s: () => String(d.getSeconds()),
      ss: () => two(d.getSeconds()),
      a: () => (d.getHours() < 12 ? 'AM' : 'PM'),
    };
    if (!known[all]) unknown = true;
    return known[all]?.() ?? all;
  });
  return unknown ? `Not converted yet: date format ${format}` : out;
}

export const builtIn = {
  uppercase: (v: any) => (v == null ? null : String(v).toUpperCase()),
  lowercase: (v: any) => (v == null ? null : String(v).toLowerCase()),
  titlecase: (v: any) => (v == null ? null : String(v).replace(/\S+/g, (w) => w[0]!.toUpperCase() + w.slice(1).toLowerCase())),
  json: (v: any) => JSON.stringify(v, null, 2),
  slice: (v: any, from: number, to?: number) => (v == null ? null : v.slice(from, to)),
  date: (v: any, format = 'mediumDate') => (v == null || v === '' || v !== v ? null : formatDate(v, format)),
};
