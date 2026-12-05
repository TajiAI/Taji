// The one choice of component per link form, for both hosts: the standalone sheet document (`main.tsx`) and a phone's
// page (`link/Sheet.tsx`'s one `import()`). It imports nothing of the page.
import { read } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import Plugins from "./Install";
import Link from "./Link";
import Welcome from "./Welcome";

export { drawnByPage } from "./Link";

export type Asked = { form: string; target: string | null; again: boolean };

/** The reads each form draws from first: in hand before its first draw, so the host shows the form, never an empty pane. */
const FIRST: Record<string, string[]> = { welcome: ["link"], plugins: ["plugins", "plugins/index"], install: ["plugins", "plugins/index"] };

/** Never rejects: a read that fails is the form's own to say. */
export const ready = async (form: string): Promise<void> => {
  await Promise.all(
    (FIRST[form] ?? ["link", "link/forms", "flows"]).map((path) => queryClient.prefetchQuery({ queryKey: ["read", path], queryFn: ({ signal }) => read(path, signal) })),
  );
};

export default function Forms({ asked }: { asked: Asked }) {
  return asked.form === "welcome" ? <Welcome /> : asked.form === "plugins" || asked.form === "install" ? <Plugins asked={asked} /> : <Link asked={asked} />;
}
