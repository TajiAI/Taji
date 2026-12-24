import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';

test("the ELK layout is a release for the mermaid Docusaurus loads: another's draws no diagram", () => {
  const theme = createRequire(createRequire(import.meta.url).resolve('@docusaurus/theme-mermaid'));
  const manifest = (name: string) => {
    const dir = theme.resolve.paths(name)!.map((at) => `${at}/${name}/package.json`).find((file) => fs.existsSync(file));
    return JSON.parse(fs.readFileSync(dir!, 'utf8'));
  };
  const major = manifest('mermaid').version.split('.')[0];
  assert.match(manifest('@mermaid-js/layout-elk').peerDependencies.mermaid ?? '', new RegExp(`^\\^${major}\\.`));
});
