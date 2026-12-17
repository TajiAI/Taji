import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import zlib from 'node:zlib';
import { compress, encodingFor, handler, wantsMarkdown } from '../serve.ts';

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'docs-serve-'));
const put = (rel: string, body: string) => {
  fs.mkdirSync(path.dirname(path.join(root, rel)), { recursive: true });
  fs.writeFileSync(path.join(root, rel), body);
};
put('index.html', 'landing');
put('404.html', 'not here');
put('guide/agent/index.html', 'agent page');
put('guide/agent.md', '# Agent');
put('llms.txt', '# Taji');
const big = 'const taji = 1;\n'.repeat(200);
put('big.js', big);
put('logo.png', 'x'.repeat(2048));
await compress(root);

const server = http.createServer(handler(root)).listen(0);
const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
const get = (p: string, accept?: string) => fetch(base + p, { headers: accept ? { accept } : {}, redirect: 'manual' });
// fetch() always offers compression and decodes it; node:http shows the bytes as sent.
const raw = (p: string, acceptEncoding?: string) =>
  new Promise<{ headers: http.IncomingHttpHeaders; body: Buffer }>((done) =>
    http.get(base + p, { headers: acceptEncoding === undefined ? {} : { 'accept-encoding': acceptEncoding } }, (res) => {
      const chunks: Buffer[] = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => done({ headers: res.headers, body: Buffer.concat(chunks) }));
    }),
  );

test.after(() => server.close());

test('a page answers HTML to a browser and names its twin', async () => {
  const r = await get('/guide/agent/', 'text/html,application/xhtml+xml,*/*;q=0.8');
  assert.equal(await r.text(), 'agent page');
  assert.equal(r.headers.get('vary'), 'Accept, Accept-Encoding');
  assert.equal(r.headers.get('link'), '</guide/agent.md>; rel="alternate"; type="text/markdown"');
  assert.equal(r.headers.get('cache-control'), 'private, max-age=300', 'a shared cache keyed on the URL would mix the two answers');
});

test('a page answers its twin when Markdown is preferred', async () => {
  const r = await get('/guide/agent/', 'text/markdown, text/html;q=0.5');
  assert.equal(r.headers.get('content-type'), 'text/markdown; charset=utf-8');
  assert.equal(r.headers.get('vary'), 'Accept, Accept-Encoding');
  assert.equal(await r.text(), '# Agent');
});

test('files are served by extension, the twin directly too', async () => {
  assert.equal(await (await get('/guide/agent.md')).text(), '# Agent');
  const llms = await get('/llms.txt');
  assert.equal(llms.headers.get('content-type'), 'text/plain; charset=utf-8');
  assert.equal(llms.headers.get('cache-control'), 'public, max-age=300');
});

test('a page without its slash redirects to it', async () => {
  const r = await get('/guide/agent?x=1');
  assert.equal(r.status, 308);
  assert.equal(r.headers.get('location'), '/guide/agent/?x=1');
});

test('a missing path or one leaving the build answers 404.html', async () => {
  for (const p of ['/nope/', '/nope.md', '/%2e%2e/%2e%2e/etc/passwd', '/guide/..%2F..%2Fpackage.json', '/%E0%A4%A']) {
    const r = await get(p);
    assert.equal(r.status, 404, p);
    assert.equal(await r.text(), 'not here');
  }
});

test('Accept ranking', () => {
  assert.equal(wantsMarkdown('text/markdown'), true);
  assert.equal(wantsMarkdown('text/plain, text/markdown;q=0.9, text/html;q=0.1'), true);
  assert.equal(wantsMarkdown('*/*'), false);
  assert.equal(wantsMarkdown(''), false);
  assert.equal(wantsMarkdown('text/html, text/markdown'), false);
});

test('compress writes variants of text files of 1 KiB or more, and nothing else', () => {
  assert.ok(fs.existsSync(path.join(root, 'big.js.br')) && fs.existsSync(path.join(root, 'big.js.gz')));
  assert.ok(!fs.existsSync(path.join(root, 'llms.txt.br')), 'under 1 KiB');
  assert.ok(!fs.existsSync(path.join(root, 'logo.png.br')), 'not text');
});

test('a text file answers the variant Accept-Encoding admits, and says it varies', async () => {
  const br = await raw('/big.js', 'gzip, deflate, br');
  assert.equal(br.headers['content-encoding'], 'br');
  assert.equal(br.headers.vary, 'Accept-Encoding');
  assert.equal(zlib.brotliDecompressSync(br.body).toString(), big);
  const gz = await raw('/big.js', 'gzip');
  assert.equal(gz.headers['content-encoding'], 'gzip');
  assert.equal(zlib.gunzipSync(gz.body).toString(), big);
  for (const ae of [undefined, 'identity', 'br;q=0, gzip;q=0']) {
    const plain = await raw('/big.js', ae);
    assert.equal(plain.headers['content-encoding'], undefined, String(ae));
    assert.equal(plain.body.toString(), big);
  }
});

test('a page varies on Accept and Accept-Encoding', async () => {
  const r = await raw('/guide/agent/', 'br');
  assert.equal(r.headers.vary, 'Accept, Accept-Encoding');
});

test('Accept-Encoding ranking', () => {
  assert.equal(encodingFor('gzip, br')?.name, 'br');
  assert.equal(encodingFor('br;q=0, gzip')?.name, 'gzip');
  assert.equal(encodingFor('*')?.name, 'br');
  assert.equal(encodingFor('*, br;q=0')?.name, 'gzip');
  assert.equal(encodingFor('identity'), null);
  assert.equal(encodingFor(''), null);
});
