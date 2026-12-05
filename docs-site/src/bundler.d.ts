// What the bundler resolves that this package's types cannot see: pnpm keeps theme-classic's declarations out of reach.
declare module '@theme/CodeBlock' {
  export default function CodeBlock(props: {
    children: import('react').ReactNode;
    className?: string;
    language?: string;
    title?: import('react').ReactNode;
  }): import('react').ReactNode;
}

declare namespace NodeJS {
  interface Require {
    context(directory: string, deep: boolean, filter: RegExp): (key: string) => { default: string };
  }
}
