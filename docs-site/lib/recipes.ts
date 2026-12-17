import fs from 'node:fs';
import path from 'node:path';
import type { Plugin } from '@docusaurus/types';
import { REPO, nav, route } from './pages.ts';

export type File = { name: string; code: string };
export type Recipe = {
  slug: string;
  label: string;
  description?: string;
  to: string;
  source: File;
  picture: { width: number; height: number; alt: string } | File;
};

const COOKBOOK = 'docs/cookbook';

// The landing's "Try it": each recipe of the index's Cookbook tab, with what its capture.json records.
export function recipes(): Recipe[] {
  const tab = nav().find((t) => t.label === 'Cookbook');
  if (!tab) throw new Error('Cookbook: tab missing from docs/README.md');
  return tab.groups
    .flatMap((g) => g.items)
    .filter((i) => i.repoPath !== `${COOKBOOK}/README.md`)
    .map((i) => {
      const slug = path.posix.basename(i.repoPath, '.md');
      const dir = path.join(REPO, COOKBOOK, 'examples', slug);
      const read = (name: string): File => ({ name, code: fs.readFileSync(path.join(dir, name), 'utf8').trimEnd() });
      const capture = JSON.parse(fs.readFileSync(path.join(dir, 'capture.json'), 'utf8'));
      const sources = Object.keys(capture.sources);
      const outputs = Object.keys(capture.outputs);
      const source = sources.find((f) => f.endsWith('.rs')) ?? sources.find((f) => f === 'calls.json');
      const output = outputs.find((f) => f.endsWith('.json'));
      if (!source) throw new Error(`${dir}: no .rs or calls.json among capture.json's sources`);
      let picture: Recipe['picture'];
      if (outputs.includes('shot.png')) {
        const png = fs.readFileSync(path.join(dir, 'shot.png'));
        const page = fs.readFileSync(path.join(REPO, i.repoPath), 'utf8');
        const alt = new RegExp(`!\\[([^\\]]+)\\]\\(examples/${slug}/shot\\.png\\)`).exec(page)?.[1];
        if (!alt) throw new Error(`${i.repoPath}: shows no examples/${slug}/shot.png with alt text`);
        picture = { width: png.readUInt32BE(16), height: png.readUInt32BE(20), alt };
      } else if (output) picture = read(output);
      // A recipe whose kernel answer is said in words, saving no output, has nothing to show beside its source.
      else return null;
      return {
        slug,
        label: i.label as string,
        ...(i.description && { description: i.description }),
        to: route(i.repoPath) as string,
        source: read(source),
        picture,
      };
    })
    .filter((r): r is Recipe => r !== null);
}

export default function recipesPlugin(): Plugin {
  return { name: 'taji-recipes', contentLoaded: async ({ actions }) => actions.setGlobalData(recipes()) };
}
