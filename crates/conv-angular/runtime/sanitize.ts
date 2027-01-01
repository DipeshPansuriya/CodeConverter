// Angular's rule for a bound address, unchanged.
const SAFE_URL = /^(?!javascript:)(?:[a-z0-9+.-]+:|[^&:\/?#]*(?:[\/?#]|$))/i;
export function sanitizeUrl(url: string): string {
  return SAFE_URL.test(url) ? url : `unsafe:${url}`;
}
