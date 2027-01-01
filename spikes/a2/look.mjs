// Row 3050: serves a built output on loopback for a look on screen. The page's
// policy lets nothing outside this computer load; what it asked for is written
// down.  node spikes/a2/look.mjs <dist folder> <port> [api origin]
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';

const [folder, port, api = ''] = process.argv.slice(2);
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.ico': 'image/x-icon', '.json': 'application/json' };
const policy = `default-src 'self'; connect-src 'self' ${api}; img-src 'self' data:; style-src 'self' 'unsafe-inline'; form-action 'self'; frame-src 'none'; object-src 'none'`;

createServer(async (request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, 'http://x').pathname));
  let file = join(folder, path);
  let body;
  try {
    body = await readFile(file);
  } catch {
    file = join(folder, 'index.html');
    body = await readFile(file);
  }
  response.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream', 'content-security-policy': policy, 'cache-control': 'no-store' });
  response.end(body);
}).listen(Number(port), '127.0.0.1');
