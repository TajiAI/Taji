"use client";

import { useId, useState, type ComponentProps } from "react";
import { CheckIcon, Loader2Icon, MinusIcon, XIcon } from "lucide-react";
import { cn } from "@/lib/utils";
import { ghostButton, mono } from "./surfaces";
import { clamp } from "../utils/range";

export type TodoStatus = "pending" | "active" | "done" | "failed" | "cancelled";

export interface TodoItem {
  id: string;
  text: string;
  status: TodoStatus;
  description?: string | undefined;
  reason?: string | undefined;
}

export function TodoList({
  items,
  revision,
  title = "Todos",
  description,
  maxVisible,
  className,
  ...props
}: Omit<ComponentProps<"div">, "children" | "items" | "revision" | "title"> & {
  items: readonly TodoItem[];
  revision?: number | undefined;
  title?: string | undefined;
  description?: string | undefined;
  maxVisible?: number | undefined;
}) {
  const done = items.filter((item) => item.status === "done").length;
  const total = items.filter((item) => item.status !== "cancelled").length;
  const visibleCount = Math.floor(
    clamp(maxVisible ?? items.length, 0, items.length),
  );
  const [expanded, setExpanded] = useState(false);
  const listId = useId();
  const hiddenItems = items.filter(
    (item, index) =>
      index >= visibleCount &&
      item.status !== "active" &&
      item.status !== "failed",
  );
  const canFold = maxVisible !== undefined && hiddenItems.length > 0;

  return (
    <div
      data-slot="todo-list"
      className={cn("tw:flex tw:w-full tw:max-w-sm tw:flex-col tw:gap-3", className)}
      {...props}
    >
      <div className="tw:flex tw:items-start tw:justify-between tw:gap-3">
        <div className="tw:min-w-0">
          <span className="tw:text-[13.5px] tw:font-medium">{title}</span>
          {description ? (
            <p className="tw:text-muted-foreground tw:text-xs tw:leading-4 tw:break-words">
              {description}
            </p>
          ) : null}
        </div>
        <span
          className={cn(
            mono,
            "tw:text-muted-foreground tw:shrink-0 tw:whitespace-nowrap tw:tabular-nums",
          )}
        >
          {revision === undefined
            ? `${done}/${total}`
            : `${done}/${total} · rev ${revision}`}
        </span>
      </div>
      <ul id={listId} className="tw:flex tw:flex-col tw:gap-1">
        {items.map((item, index) => {
          const collapsed =
            canFold &&
            index >= visibleCount &&
            item.status !== "active" &&
            item.status !== "failed";
          const rowClassName =
            "tw:fade-in tw:slide-in-from-bottom-1 tw:animate-in tw:fill-mode-both tw:flex tw:items-start tw:gap-2.5 tw:py-0.5 tw:text-[13.5px] tw:duration-300 tw:motion-reduce:animate-none";
          const row = (
            <>
              <span
                aria-hidden
                className="tw:flex tw:size-4 tw:h-5 tw:shrink-0 tw:items-center tw:justify-center"
              >
                {item.status === "done" ? (
                  <span className="tw:border-foreground/20 tw:bg-foreground/[0.06] tw:flex tw:size-3.5 tw:items-center tw:justify-center tw:rounded-[5px] tw:border">
                    <CheckIcon className="tw:text-muted-foreground tw:size-2.5" />
                  </span>
                ) : item.status === "failed" ? (
                  <span className="tw:flex tw:size-3.5 tw:items-center tw:justify-center tw:rounded-[5px] tw:border tw:border-red-600/25 tw:bg-red-600/[0.08] tw:dark:border-red-400/25 tw:dark:bg-red-400/[0.08]">
                    <XIcon className="tw:size-2.5 tw:text-red-600 tw:dark:text-red-400" />
                  </span>
                ) : item.status === "cancelled" ? (
                  <span className="tw:border-foreground/15 tw:text-muted-foreground tw:flex tw:size-3.5 tw:items-center tw:justify-center tw:rounded-[5px] tw:border">
                    <MinusIcon className="tw:size-2.5" />
                  </span>
                ) : item.status === "active" ? (
                  <Loader2Icon className="tw:size-3.5 tw:animate-spin tw:text-blue-500 tw:motion-reduce:animate-none tw:dark:text-blue-400" />
                ) : (
                  <span className="tw:border-foreground/15 tw:size-3.5 tw:rounded-[5px] tw:border" />
                )}
              </span>
              <span className="tw:sr-only">{item.status}</span>
              <div className="tw:min-w-0 tw:flex-1 tw:leading-5 tw:break-words">
                <span
                  className={cn(
                    item.status === "done" &&
                      "tw:text-muted-foreground tw:line-through tw:decoration-[1.5px]",
                    item.status === "active" && "tw:text-foreground/90",
                    item.status === "pending" && "tw:text-muted-foreground",
                    item.status === "failed" &&
                      "tw:text-red-600 tw:dark:text-red-400",
                    item.status === "cancelled" &&
                      "tw:text-muted-foreground tw:line-through tw:decoration-[1.5px]",
                  )}
                >
                  {item.text}
                </span>
                {item.status === "failed" ? (
                  item.reason ? (
                    <p className="tw:text-muted-foreground tw:text-xs tw:leading-4 tw:break-words">
                      {item.reason}
                    </p>
                  ) : null
                ) : item.status !== "cancelled" && item.description ? (
                  <p className="tw:text-muted-foreground tw:text-xs tw:leading-4 tw:break-words">
                    {item.description}
                  </p>
                ) : null}
              </div>
            </>
          );

          if (collapsed && !expanded) return null;

          return (
            <li
              key={item.id}
              data-status={item.status}
              className={rowClassName}
            >
              {row}
            </li>
          );
        })}
      </ul>
      {canFold ? (
        <button
          type="button"
          aria-expanded={expanded}
          aria-controls={listId}
          onClick={() => setExpanded((current) => !current)}
          className={cn(
            ghostButton,
            "tw:self-start tw:px-2 tw:py-1 tw:text-xs tw:font-medium",
          )}
        >
          {expanded ? "Show less" : `Show ${hiddenItems.length} more`}
        </button>
      ) : null}
    </div>
  );
}
