import type { Step } from "../shell/first";

const NAMES: Record<Step, string> = { agents: "Agents", seal: "Vault", accounts: "Accounts", plugins: "Plugins" };

/** The first run's steps in its top bar: those before `at` done, `at` current, the rest next. */
export default function Progress({ steps, at }: { steps: Step[]; at: Step }) {
  const now = steps.indexOf(at);
  return (
    <ol className="first-progress" aria-label={`Step ${now + 1} of ${steps.length}`} data-eid="first.progress">
      {steps.map((step, i) => (
        <li key={step} data-eid={`first.progress.${step}`} data-state={i < now ? "done" : i === now ? "now" : "next"} aria-current={i === now ? "step" : undefined}>
          {NAMES[step]}
        </li>
      ))}
    </ol>
  );
}
