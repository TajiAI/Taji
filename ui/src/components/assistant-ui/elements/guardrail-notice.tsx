"use client";

import type { ComponentProps } from "react";
import { ShieldIcon } from "lucide-react";
import { cn } from "@/lib/utils";
import { mono, paper } from "./surfaces";

export function GuardrailNotice({
  title,
  explanation,
  policy,
  alternatives,
  onPick,
  className,
  ...props
}: Omit<
  ComponentProps<"div">,
  "children" | "title" | "explanation" | "policy" | "alternatives" | "onPick"
> & {
  title: string;
  explanation: string;
  policy: string;
  alternatives: readonly string[];
  onPick?: (alternative: string) => void;
}) {
  return (
    <div
      data-slot="guardrail-notice"
      className={cn(
        paper,
        "tw:flex tw:w-full tw:max-w-sm tw:flex-col tw:gap-3 tw:rounded-[20px] tw:p-4",
        className,
      )}
      {...props}
    >
      <div className="tw:flex tw:items-center tw:gap-2.5">
        <span className="tw:flex tw:size-7 tw:shrink-0 tw:items-center tw:justify-center tw:rounded-lg tw:bg-amber-500/12 tw:text-amber-600 tw:dark:text-amber-400">
          <ShieldIcon className="tw:size-3.5" />
        </span>
        <span className="tw:min-w-0 tw:flex-1 tw:truncate tw:text-[13.5px] tw:font-medium">
          {title}
        </span>
        <span className={cn(mono, "tw:text-muted-foreground tw:shrink-0")}>
          {policy}
        </span>
      </div>

      <p className="tw:text-foreground/60 tw:text-xs tw:leading-relaxed">
        {explanation}
      </p>

      {alternatives.length > 0 && (
        <div className="tw:flex tw:flex-col tw:gap-1.5">
          <span className={cn(mono, "tw:text-muted-foreground")}>try instead</span>
          {alternatives.map((alternative) =>
            onPick ? (
              <button
                key={alternative}
                type="button"
                onClick={() => onPick(alternative)}
                className="tw:hover:bg-foreground/[0.04] tw:text-foreground/70 tw:hover:text-foreground/95 tw:-mx-1.5 tw:rounded-lg tw:px-1.5 tw:py-1 tw:text-start tw:text-[13px] tw:transition-colors"
              >
                {alternative}
              </button>
            ) : (
              <span
                key={alternative}
                className="tw:text-foreground/70 tw:-mx-1.5 tw:rounded-lg tw:px-1.5 tw:py-1 tw:text-start tw:text-[13px]"
              >
                {alternative}
              </span>
            ),
          )}
        </div>
      )}
    </div>
  );
}
