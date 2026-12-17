// The one choice of component per link form, for both hosts: the standalone sheet document (`main.tsx`) and a phone's
// page (`link/Sheet.tsx`'s one `import()`). It imports nothing of the page.
import { read } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import Arm from "./Arm";
import Plugins from "./Install";
import Link from "./Link";
import Live from "./Live";
import Seal from "./Seal";
import Welcome from "./Welcome";

export { drawnByPage } from "./Link";

export type Asked = { form: string; target: string | null; again: boolean };

/** The reads each form draws from first: in hand before its first draw, so the host shows the form, never an empty pane. */
const FIRST: Record<string, string[]> = { welcome: ["link"], seal: ["link"], plugins: ["plugins", "plugins/index"], install: ["plugins", "plugins/index"], arm: [], live: [], resume: ["strategies"] };

/** Never rejects: a read that fails is the form's own to say. */
export const ready = async (form: string, target?: string | null): Promise<void> => {
  const paths = form === "arm" && target ? [`strategies/${target}/arm`] : form === "live" && target ? [`plugins/${target}/live`] : (FIRST[form] ?? ["link", "link/forms", "flows"]);
  await Promise.all(
    paths.map((path) => queryClient.prefetchQuery({ queryKey: ["read", path], queryFn: ({ signal }) => read(path, signal) })),
  );
};

export default function Forms({ asked }: { asked: Asked }) {
  return asked.form === "welcome" ? <Welcome /> : asked.form === "seal" ? <Seal /> : asked.form === "plugins" || asked.form === "install" ? <Plugins asked={asked} /> : asked.form === "arm" || asked.form === "resume" ? <Arm target={asked.target} resume={asked.form === "resume"} /> : asked.form === "live" ? <Live target={asked.target} /> : <Link asked={asked} />;
}
