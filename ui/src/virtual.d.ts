// `ui/plugins.vite.ts`'s module: every plugin's `plugin.tsx` the build found.
declare module "virtual:taji-plugins" {
  const plugins: import("@taji/plugin").Plugin[];
  export default plugins;
}
