"use client";

import { Children, type ComponentProps, type ReactNode, useState } from "react";
import {
  Ban,
  CheckIcon,
  ChevronRightIcon,
  Loader2Icon,
  XIcon,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { mono, paper } from "./surfaces";

export type TaskCardState =
  | "working"
  | "waiting"
  | "done"
  | "failed"
  | "cancelled";

const isRenderable = (node: ReactNode) =>
  node !== undefined && node !== null && node !== false && node !== true;

export function TaskStateIcon({
  state,
  className,
}: {
  state: TaskCardState;
  className?: string;
}) {
  if (state === "done") {
    return (
      <CheckIcon
        aria-hidden
        className={cn("tw:size-3.5 tw:shrink-0 tw:text-emerald-500", className)}
      />
    );
  }
  if (state === "failed") {
    return (
      <XIcon
        aria-hidden
        className={cn("tw:text-destructive tw:size-3.5 tw:shrink-0", className)}
      />
    );
  }
  if (state === "cancelled") {
    return (
      <Ban
        aria-hidden
        className={cn("tw:text-muted-foreground tw:size-3.5 tw:shrink-0", className)}
      />
    );
  }
  if (state === "working") {
    return (
      <Loader2Icon
        aria-hidden
        className={cn(
          "tw:text-muted-foreground tw:size-3.5 tw:shrink-0 tw:animate-spin tw:motion-reduce:animate-none",
          className,
        )}
      />
    );
  }
  return (
    <span
      aria-hidden
      className={cn(
        "tw:border-foreground/35 tw:m-1 tw:size-1.5 tw:shrink-0 tw:rounded-full tw:border",
        className,
      )}
    />
  );
}

export function TaskCard({
  label,
  meta,
  state,
  elapsed,
  actions,
  trailing,
  result,
  open,
  onOpenChange,
  children,
  className,
  ...props
}: Omit<
  ComponentProps<"div">,
  "children" | "label" | "state" | "result" | "open" | "onOpenChange"
> & {
  label: string;
  meta?: string | undefined;
  state: TaskCardState;
  elapsed?: string | undefined;
  actions?: ReactNode | undefined;
  /** Beside the header, outside its toggle: a small act, the row's own Stop (Taji's addition). */
  trailing?: ReactNode | undefined;
  result?: ReactNode | undefined;
  open?: boolean | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
  children?: ReactNode | undefined;
}) {
  const hasTranscript = Children.toArray(children).length > 0;
  const inert = open !== undefined && onOpenChange === undefined;
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false);
  const isOpen = open ?? uncontrolledOpen;
  const toggle = () => {
    const next = !isOpen;
    if (open === undefined) setUncontrolledOpen(next);
    onOpenChange?.(next);
  };

  return (
    <div
      data-slot="task-card"
      data-state={state}
      className={cn(
        paper,
        "tw:flex tw:w-full tw:max-w-sm tw:flex-col tw:overflow-hidden tw:rounded-2xl",
        className,
      )}
      {...props}
    >
      <div className="tw:flex tw:min-w-0 tw:items-center">
        <button
          type="button"
          aria-expanded={hasTranscript ? isOpen : undefined}
          disabled={!hasTranscript || inert}
          onClick={toggle}
          className="tw:hover:enabled:bg-foreground/[0.03] tw:flex tw:min-w-0 tw:flex-1 tw:items-center tw:gap-2.5 tw:px-3.5 tw:py-2.5 tw:text-start tw:transition-colors tw:disabled:cursor-default"
        >
          <TaskStateIcon state={state} />
          <span className="tw:sr-only">{state}</span>
          <span className="tw:min-w-0 tw:flex-1 tw:truncate tw:text-[13.5px]">{label}</span>
          {meta !== undefined && (
            <span
              className={cn(
                mono,
                "tw:text-muted-foreground tw:max-w-24 tw:shrink-0 tw:truncate",
              )}
            >
              {meta}
            </span>
          )}
          {elapsed !== undefined && (
            <span
              className={cn(mono, "tw:text-muted-foreground tw:shrink-0 tw:tabular-nums")}
            >
              {elapsed}
            </span>
          )}
          {hasTranscript && (
            <ChevronRightIcon
              aria-hidden
              className={cn(
                "tw:text-muted-foreground tw:size-3 tw:shrink-0 tw:transition-transform tw:duration-200 tw:motion-reduce:transition-none",
                isOpen && "tw:rotate-90",
              )}
            />
          )}
        </button>
        {isRenderable(trailing) && <div className="tw:shrink-0 tw:pe-2">{trailing}</div>}
      </div>
      {isRenderable(actions) && (
        <div
          data-slot="task-card-actions"
          className="tw:border-border/60 tw:border-t tw:px-3.5 tw:py-2.5"
        >
          {actions}
        </div>
      )}
      {hasTranscript && isOpen && (
        <div
          data-slot="task-card-transcript"
          className="tw:border-border/60 tw:flex tw:flex-col tw:gap-2 tw:border-t tw:px-3.5 tw:py-2.5"
        >
          {children}
        </div>
      )}
      {isRenderable(result) && (
        <div
          data-slot="task-card-result"
          className="tw:border-border/60 tw:text-foreground/70 tw:border-t tw:px-3.5 tw:py-2 tw:text-xs tw:leading-relaxed"
        >
          {result}
        </div>
      )}
    </div>
  );
}
