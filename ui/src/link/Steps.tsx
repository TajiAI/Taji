import { useEffect, useId, useRef, useState, type ReactNode, type Ref } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import Said, { type SaidValue } from "@taji/kit/ui/Said";
import "./steps.css";

/** `say` absent: the head draws the title alone. */
export type RailStep = { id: string; title: string; say?: string; done: boolean; yours?: boolean };

export type StepsProps = {
  steps: RailStep[];
  stand: string | null;
  status: ReactNode;
  /** A line said through the same region in `status`'s place, re-announced even when its text repeats. */
  said?: SaidValue | null;
  /** An agent is offered: a step of the user's own wears its caption. */
  lane?: boolean;
  /** The hand-off's agent name: an undone step not of the user's own wears it as its caption. */
  agent?: string;
  /** The last screen is the body: it replaces the standing step's head. */
  last?: boolean;
  onStand: (id: string) => void;
  children?: ReactNode;
};

/** A flow's progress, folded: "Step N of M" and one segment a step, its list one line a step on a press; the standing step's header over `children`; a click only goes back. */
export function Steps({ steps, stand, status, said, lane, agent, last, onStand, children }: StepsProps) {
  const list = useId();
  const [open, setOpen] = useState(false);
  const current = steps.find((step) => step.id === stand) ?? null;
  const standAt = steps.findIndex((step) => step.id === stand);
  const state = (step: RailStep) => (last || step.done ? "done" : step.id === stand ? "now" : "todo");
  // A step the kernel moves to takes focus on its title, so a screen reader starts reading where the flow now is.
  const title = useRef<HTMLHeadingElement>(null);
  const was = useRef(stand);
  useEffect(() => {
    if (was.current === stand) return;
    was.current = stand;
    title.current?.focus();
  }, [stand]);
  const at = standAt >= 0 ? standAt + 1 : Math.min(steps.filter((step) => step.done).length + 1, steps.length);

  return (
    <div className="ls-steps-box">
      <div className="ls-progress">
        <button type="button" className="ls-fold" aria-expanded={open} aria-controls={list} data-eid="link.steps.fold" onClick={() => setOpen(!open)}>
          {open ? <ChevronDown size={16} strokeWidth={1.75} aria-hidden="true" /> : <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />}
          <span className="num">
            {last ? (steps.length === 2 ? "Both steps done" : steps.length === 1 ? "Step done" : `All ${steps.length} steps done`) : `Step ${at} of ${steps.length}`}
          </span>
        </button>
        <span className="ls-segs" aria-hidden="true" data-eid="link.steps.progress">
          {steps.map((step) => (
            <span key={step.id} className="ls-seg" data-state={state(step)} />
          ))}
        </span>
      </div>
      {open && (
        <div id={list}>
          {/* Safari drops a list's semantics under `list-style:none` and flex. */}
          <ol className="ls-rail-list" role="list">
            {steps.map((step, index) => {
              const standing = !last && step.id === stand;
              const here = state(step);
              const ahead = !last && index > standAt;
              const owner = here === "done" ? null : lane && step.yours ? "Yours" : agent || null;
              return (
                <li key={step.id}>
                  <button
                    type="button"
                    className={standing ? "ls-rail-step ls-rail-step-standing" : "ls-rail-step"}
                    data-eid={`link.steps.${step.id}`}
                    aria-current={standing ? "step" : undefined}
                    aria-disabled={ahead || undefined}
                    onClick={() => !ahead && onStand(step.id)}
                  >
                    <span className="ls-rail-step-num num">{index + 1}</span>
                    <span className="ls-rail-step-label">
                      {step.title}
                      {owner && <span className="ls-yours"> {owner}</span>}
                    </span>
                    <span className={`ls-rail-step-state ${here}`}>
                      <span className={here === "todo" ? "glyph ring" : "dot"} aria-hidden="true" />
                      {here === "done" ? "Done" : here === "now" ? "Now" : "To do"}
                    </span>
                  </button>
                </li>
              );
            })}
          </ol>
        </div>
      )}

      <div key={stand ?? ""} className="ls-steps-body ls-enter" data-eid="link.steps.body">
        {current !== null && !last && <StepHead title={current.title} say={current.say} status={status} said={said} titleRef={title} />}
        {children}
      </div>
    </div>
  );
}

/** A step's head: its title, its `say` and the one live region its well or an agent's line is said through; a flow of one step draws it without the fold. */
export function StepHead({ title, say, status, said, titleRef }: { title?: string; say?: string; status: ReactNode; said?: SaidValue | null; titleRef?: Ref<HTMLHeadingElement> }) {
  return (
    <div className="ls-steps-head">
      {title !== undefined && (
        <h3 ref={titleRef} tabIndex={-1} className="ls-steps-title">
          {title}
        </h3>
      )}
      {say !== undefined && <p className="t-body ls-steps-say">{say}</p>}
      <Said as="p" className="t-body ls-steps-status" said={said}>
        {status}
      </Said>
    </div>
  );
}
