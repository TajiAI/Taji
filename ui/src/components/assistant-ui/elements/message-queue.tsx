"use client";

import type { ComponentProps } from "react";
import { XIcon } from "lucide-react";
import { cn } from "@/lib/utils";
import { field, ghostButton, mono } from "./surfaces";

export interface QueuedMessage {
  id: string;
  text: string;
  /** Taji: sent, and not in the kernel's queue yet: nothing to remove. */
  pending?: boolean | undefined;
}

/** Taji: the registry's queue without its running row; the composer already shows the turn running. */
export function MessageQueue({
  queued,
  onCancel,
  className,
  ...props
}: Omit<ComponentProps<"div">, "children" | "onCancel"> & {
  queued: readonly QueuedMessage[];
  onCancel?: (id: string) => void;
}) {
  return (
    <div
      data-slot="message-queue"
      className={cn("tw:flex tw:w-full tw:flex-col tw:gap-1", className)}
      {...props}
    >
      <div className="tw:flex tw:items-baseline tw:justify-between tw:px-1">
        <span className={cn(mono, "tw:text-muted-foreground")}>
          {queued.length} queued
        </span>
        <span className={cn(mono, "tw:text-muted-foreground")}>
          sends when this finishes
        </span>
      </div>

      <ul className="tw:flex tw:flex-col tw:gap-1">
        {queued.map((message, index) => (
          <li
            key={message.id}
            data-eid="agent.queue.row"
            className={cn(
              field,
              "tw:fade-in tw:slide-in-from-bottom-1 tw:animate-in tw:fill-mode-both tw:flex tw:items-center tw:gap-2.5 tw:rounded-lg tw:py-1 tw:pr-1 tw:pl-3 tw:duration-300",
            )}
          >
            <span
              className={cn(
                mono,
                "tw:text-muted-foreground tw:w-3 tw:shrink-0 tw:tabular-nums",
              )}
            >
              {index + 1}
            </span>
            <span className="tw:text-muted-foreground tw:min-w-0 tw:flex-1 tw:truncate">
              {message.text}
            </span>
            {onCancel && !message.pending && (
              <button
                type="button"
                aria-label={`Remove "${message.text}" from the queue`}
                onClick={() => onCancel(message.id)}
                className={cn(ghostButton, "tw:size-6 tw:shrink-0")}
              >
                <XIcon className="tw:size-3.5" />
              </button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
