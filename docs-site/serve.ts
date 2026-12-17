// Serves a built site (`pnpm build`, run with DOCS_URL set) on PORT: `node serve.ts [buildDir]`.
// A page asked for with `Accept: text/markdown` preferred answers its `.md` twin, which a static host cannot do.
// `node serve.ts --compress [buildDir]`, the build's last step, writes each text file's `.br` and `.gz` beside it.
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import zlib from 'node:zlib';

const TYPES: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.md': 'text/markdown; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
  '.ts': 'text/plain; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.json': 'application/json',
  '.xml': 'application/xml',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.webp': 'image/webp',
  '.gif': 'image/gif',
  '.ico': 'image/x-icon',
  '.woff2': 'font/woff2',
  '.wasm': 'application/wasm',
};

// q of `type` in an Accept header; `*/*` and `text/*` count, as RFC 9110 §12.5.1 ranks them.
function q(accept: string, type: string): number {
  let best = -1;
  let found = 0;
  for (const part of accept.split(',')) {
    const [range, ...params] = part.trim().toLowerCase().split(';');
    const rank = range === type ? 3 : range === `${type.split('/')[0]}/*` ? 2 : range === '*/*' ? 1 : 0;
    if (rank === 0 || rank <= best) continue;
    const qp = params.map((p) => p.trim()).find((p) => p.startsWith('q='));
    best = rank;
    found = qp ? Number(qp.slice(2)) || 0 : 1;
  }
  return found;
}

export const wantsMarkdown = (accept: string) => q(accept, 'text/markdown') > q(accept, 'text/html');

// Railway's edge does not compress, so the build carries each text file's variants; preferred first.
const ENCODINGS = [
  { name: 'br', ext: '.br', make: promisify(zlib.brotliCompress) },
  { name: 'gzip', ext: '.gz', make: promisify(zlib.gzip) },
] as const;
const COMPRESSIBLE = new Set(['.html', '.md', '.txt', '.ts', '.css', '.js', '.json', '.xml', '.svg', '.wasm']);

// The encoding to answer with: the first of ENCODINGS the Accept-Encoding header admits (q > 0, `*` included).
export function encodingFor(acceptEncoding: string): (typeof ENCODINGS)[number] | null {
  const qs = new Map<string, number>();
  for (const part of acceptEncoding.toLowerCase().split(',')) {
    const [coding, ...params] = part.trim().split(';');
    const qp = params.map((p) => p.trim()).find((p) => p.startsWith('q='));
    if (coding) qs.set(coding, qp ? Number(qp.slice(2)) || 0 : 1);
  }
  return ENCODINGS.find((e) => (qs.get(e.name) ?? qs.get('*') ?? 0) > 0) ?? null;
}

// Writes `<file>.br` and `<file>.gz` beside every compressible file of 1 KiB or more.
export async function compress(root: string): Promise<void> {
  const files = (fs.readdirSync(root, { recursive: true }) as string[])
    .map((rel) => path.join(root, rel))
    .filter((f) => COMPRESSIBLE.has(path.extname(f)) && fs.statSync(f).isFile() && fs.statSync(f).size >= 1024);
  await Promise.all(
    files.flatMap((f) => {
      const body = fs.readFileSync(f);
      return ENCODINGS.map(async (e) => fs.writeFileSync(f + e.ext, await e.make(body)));
    }),
  );
}

// Railway's CDN keys on the URL alone, not `Vary`, so a negotiated page is kept out of it with `private`;
// Docusaurus fingerprints `/assets/`, so those never change under their URL.
function cacheFor(url: string): string {
  if (url.startsWith('/assets/')) return 'public, max-age=31536000, immutable';
  const p = url.split('?')[0];
  return p.endsWith('/') ? 'private, max-age=300' : 'public, max-age=300';
}

function inside(root: string, rel: string): string | null {
  const p = path.join(root, rel);
  return p.startsWith(root + path.sep) && fs.existsSync(p) && fs.statSync(p).isFile() ? p : null;
}

export function handler(root: string): http.RequestListener {
  root = path.resolve(root);
  const notFound = fs.readFileSync(path.join(root, '404.html'));
  return (req, res) => {
    const encoding = encodingFor(String(req.headers['accept-encoding'] ?? ''));
    const send = (status: number, file: string | Buffer, headers: Record<string, string> = {}) => {
      const variant = typeof file === 'string' && encoding && fs.existsSync(file + encoding.ext);
      if (typeof file === 'string' && COMPRESSIBLE.has(path.extname(file))) {
        headers.vary = headers.vary ? `${headers.vary}, Accept-Encoding` : 'Accept-Encoding';
      }
      if (variant) headers['content-encoding'] = encoding.name;
      res.writeHead(status, { 'cache-control': cacheFor(req.url ?? '/'), ...headers });
      if (req.method === 'HEAD') return res.end();
      typeof file === 'string' ? fs.createReadStream(variant ? file + encoding.ext : file).pipe(res) : res.end(file);
    };
    const missing = () => send(404, notFound, { 'content-type': TYPES['.html'] });
    if (req.method !== 'GET' && req.method !== 'HEAD') return send(405, Buffer.from(''), { allow: 'GET, HEAD' });
    const url = new URL(req.url ?? '/', 'http://docs');
    let rel: string;
    try {
      rel = decodeURIComponent(url.pathname);
    } catch {
      return missing();
    }
    if (rel.includes('\0') || rel.split('/').includes('..')) return missing();
    if (!rel.endsWith('/') && !path.extname(rel) && inside(root, `${rel}/index.html`)) {
      return send(308, Buffer.from(''), { location: `${rel}/${url.search}` });
    }
    if (!rel.endsWith('/')) {
      const file = inside(root, rel);
      return file ? send(200, file, { 'content-type': TYPES[path.extname(file)] ?? 'application/octet-stream' }) : missing();
    }
    const page = inside(root, `${rel}index.html`);
    if (!page) return missing();
    const twinPath = rel === '/' ? null : `${rel.slice(0, -1)}.md`;
    const twin = twinPath && inside(root, twinPath);
    const headers: Record<string, string> = { vary: 'Accept' };
    if (twin) headers.link = `<${twinPath}>; rel="alternate"; type="text/markdown"`;
    if (twin && wantsMarkdown(req.headers.accept ?? '')) return send(200, twin, { ...headers, 'content-type': TYPES['.md'] });
    return send(200, page, { ...headers, 'content-type': TYPES['.html'] });
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url) && process.argv[2] === '--compress') {
  await compress(process.argv[3] ?? path.join(path.dirname(fileURLToPath(import.meta.url)), 'build'));
} else if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = process.argv[2] ?? path.join(path.dirname(fileURLToPath(import.meta.url)), 'build');
  const port = Number(process.env.PORT ?? 3000);
  http.createServer(handler(root)).listen(port, () => console.log(`docs on :${port} from ${root}`));
}
