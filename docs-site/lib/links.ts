import path from 'node:path';
import { GITHUB, REPO, route } from './pages.ts';

type Node = { type: string; url?: string; children?: Node[] };

const NOT_RELATIVE = /^([a-z][a-z0-9+.-]*:|#|\/)/i;

export function rewrite(url: string, from: string): string {
  if (NOT_RELATIVE.test(url)) return url;
  const hash = url.indexOf('#');
  const file = hash < 0 ? url : url.slice(0, hash);
  const fragment = hash < 0 ? '' : url.slice(hash);
  const target = path.posix.join(path.posix.dirname(from), decodeURI(file));
  return (route(target) ?? GITHUB + target) + fragment;
}

export default function links() {
  return (tree: Node, file: { path: string }) => {
    const from = path.relative(REPO, file.path).split(path.sep).join('/');
    const walk = (node: Node) => {
      if ((node.type === 'link' || node.type === 'definition') && node.url) {
        node.url = rewrite(node.url, from);
      }
      node.children?.forEach(walk);
    };
    walk(tree);
  };
}
