"use client";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";
import {
  AuiIf,
  ThreadListItemPrimitive,
  ThreadListPrimitive,
  useAuiState,
} from "@assistant-ui/react";
import {
  Loader2Icon,
  PencilIcon,
  PlusIcon,
  SearchIcon,
  Trash2Icon,
} from "lucide-react";
import {
  createContext,
  forwardRef,
  Fragment,
  useContext,
  useMemo,
  useState,
  useSyncExternalStore,
  type ComponentPropsWithoutRef,
  type FC,
} from "react";

export const ThreadList: FC = () => {
  const [search, setSearch] = useState("");
  const hasThreads = useAuiState((s) => s.threads.threadIds.length > 0);

  return (
    <ThreadListRoot>
      <ThreadListNew />
      {hasThreads && (
        <ThreadListSearch value={search} onValueChange={setSearch} />
      )}
      <ThreadListItems searchQuery={hasThreads ? search : ""} />
    </ThreadListRoot>
  );
};

export const ThreadListSearch = forwardRef<
  HTMLInputElement,
  Omit<ComponentPropsWithoutRef<typeof Input>, "value" | "onChange"> & {
    value: string;
    onValueChange: (value: string) => void;
  }
>(({ className, value, onValueChange, ...props }, ref) => {
  return (
    <div data-slot="aui_thread-list-search" className="tw:relative tw:px-0.5 tw:py-1">
      <SearchIcon
        data-slot="aui_thread-list-search-icon"
        className="tw:text-muted-foreground tw:pointer-events-none tw:absolute tw:start-3 tw:top-1/2 tw:size-4 tw:-translate-y-1/2"
      />
      <Input
        ref={ref}
        type="search"
        value={value}
        onChange={(event) => onValueChange(event.target.value)}
        aria-label="Search chats"
        placeholder="Search chats"
        className={cn("tw:h-8 tw:ps-8 tw:text-sm", className)}
        {...props}
      />
    </div>
  );
});

ThreadListSearch.displayName = "ThreadListSearch";

export const ThreadListRoot: FC<
  ComponentPropsWithoutRef<typeof ThreadListPrimitive.Root>
> = ({ className, ...props }) => {
  return (
    <ThreadListPrimitive.Root
      data-slot="aui_thread-list-root"
      className={cn("tw:flex tw:flex-col tw:gap-0.5", className)}
      {...props}
    />
  );
};

export const ThreadListItems: FC<
  ComponentPropsWithoutRef<"div"> & { searchQuery?: string }
> = ({ className, searchQuery = "", ...props }) => {
  return (
    <div
      data-slot="aui_thread-list-items"
      className={cn("tw:flex tw:flex-col tw:gap-0.5", className)}
      {...props}
    >
      <AuiIf condition={(s) => s.threads.isLoading}>
        <ThreadListSkeleton />
      </AuiIf>
      <AuiIf condition={(s) => !s.threads.isLoading}>
        <ThreadListItemGroups searchQuery={searchQuery} />
      </AuiIf>
    </div>
  );
};

const dateGroupLabel = (
  date: Date | undefined,
  startOfToday: number,
  startOfYesterday: number,
): string => {
  if (!date || date.getTime() >= startOfToday) return "Today";
  if (date.getTime() >= startOfYesterday) return "Yesterday";
  return "Earlier";
};

const startOfLocalDay = (date: Date) =>
  new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();

const subscribeToNextDay = (onDayChange: () => void) => {
  let timeout: number;
  const scheduleNextDay = () => {
    const now = new Date();
    const startOfTomorrow = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() + 1,
    ).getTime();
    timeout = window.setTimeout(() => {
      onDayChange();
      scheduleNextDay();
    }, startOfTomorrow - now.getTime());
  };
  scheduleNextDay();
  return () => window.clearTimeout(timeout);
};

const getStartOfToday = () => startOfLocalDay(new Date());

// A server render and hydration see no day start, so a prerender never reads
// the clock; a client-only mount groups on its first render.
const getServerStartOfToday = () => undefined;

const useStartOfToday = () =>
  useSyncExternalStore<number | undefined>(
    subscribeToNextDay,
    getStartOfToday,
    getServerStartOfToday,
  );

export type ThreadListGroup = { label: string; indices: number[] };

/**
 * Filters the thread list by title and buckets the matches by last activity
 * (Today, Yesterday, Earlier). `groups` is null when no thread carries a date
 * or while the local day start is unknown during server render and hydration,
 * in which case `filteredIndices` keeps the runtime order.
 */
export const useThreadListGroups = (searchQuery = "") => {
  const threadIds = useAuiState((s) => s.threads.threadIds);
  const threadItems = useAuiState((s) => s.threads.threadItems);

  const query = searchQuery.trim().toLowerCase();
  const startOfToday = useStartOfToday();

  return useMemo(() => {
    const itemsById = new Map(threadItems.map((item) => [item.id, item]));
    const dates = threadIds.map((id) => itemsById.get(id)?.lastMessageAt);
    const filteredIndices = threadIds
      .map((id, index) => ({ id, index }))
      .filter(
        ({ id }) =>
          !query ||
          (itemsById.get(id)?.title || "Untitled chat")
            .toLowerCase()
            .includes(query),
      )
      .map(({ index }) => index);
    if (
      startOfToday === undefined ||
      !filteredIndices.some((index) => dates[index])
    ) {
      return { threadIds, filteredIndices, groups: null };
    }

    const yesterday = new Date(startOfToday);
    yesterday.setDate(yesterday.getDate() - 1);
    const startOfYesterday = yesterday.getTime();
    const time = (index: number) =>
      dates[index]?.getTime() ?? Number.MAX_SAFE_INTEGER;
    const sorted = [...filteredIndices].sort((a, b) => time(b) - time(a));

    const result: ThreadListGroup[] = [];
    for (const index of sorted) {
      const label = dateGroupLabel(
        dates[index],
        startOfToday,
        startOfYesterday,
      );
      const lastGroup = result[result.length - 1];
      if (lastGroup?.label === label) {
        lastGroup.indices.push(index);
      } else {
        result.push({ label, indices: [index] });
      }
    }
    return { threadIds, filteredIndices, groups: result };
  }, [threadIds, threadItems, query, startOfToday]);
};

const ThreadListItemGroups: FC<{ searchQuery?: string }> = ({
  searchQuery = "",
}) => {
  const { threadIds, filteredIndices, groups } =
    useThreadListGroups(searchQuery);
  const query = searchQuery.trim();

  if (query && filteredIndices.length === 0) {
    return (
      <div
        data-slot="aui_thread-list-empty"
        className="tw:text-muted-foreground tw:px-2.5 tw:py-4 tw:text-sm"
      >
        No threads found
      </div>
    );
  }

  if (!groups) {
    return filteredIndices.map((index) => (
      <ThreadListPrimitive.ItemByIndex
        key={threadIds[index]}
        index={index}
        components={{ ThreadListItem }}
      />
    ));
  }

  return groups.map((group) => (
    <Fragment key={group.label}>
      <div
        data-slot="aui_thread-list-group-label"
        className="tw:text-muted-foreground tw:px-2.5 tw:pt-3 tw:pb-1 tw:text-xs tw:font-medium"
      >
        {group.label}
      </div>
      {group.indices.map((index) => (
        <ThreadListPrimitive.ItemByIndex
          key={threadIds[index]}
          index={index}
          components={{ ThreadListItem }}
        />
      ))}
    </Fragment>
  ));
};

export const ThreadListNew = forwardRef<
  HTMLButtonElement,
  ComponentPropsWithoutRef<typeof Button> & { labelClassName?: string }
>(({ className, labelClassName, children, ...props }, ref) => {
  return (
    <ThreadListPrimitive.New render={<Button ref={ref} variant="ghost" data-slot="aui_thread-list-new" className={cn(
                "tw:hover:bg-muted tw:data-active:bg-muted tw:h-8 tw:justify-start tw:gap-2 tw:rounded-md tw:px-2.5 tw:text-sm tw:font-normal",
                className,
              )} {...props} />}>{children ?? (
                <>
                  <PlusIcon
                    data-slot="aui_thread-list-new-icon"
                    className="tw:size-4 tw:shrink-0"
                  />
                  <span
                    data-slot="aui_thread-list-new-label"
                    className={cn("tw:whitespace-nowrap", labelClassName)}
                  >
                    New chat
                  </span>
                </>
              )}</ThreadListPrimitive.New>
  );
});

ThreadListNew.displayName = "ThreadListNew";

const ThreadListSkeleton: FC = () => {
  return (
    <div
      role="status"
      aria-label="Loading threads"
      className="tw:flex tw:flex-col tw:gap-0.5"
    >
      {Array.from({ length: 5 }, (_, i) => (
        <div
          key={i}
          aria-hidden="true"
          data-slot="aui_thread-list-skeleton-wrapper"
          className="tw:flex tw:h-8 tw:items-center tw:px-2.5"
        >
          <Skeleton
            data-slot="aui_thread-list-skeleton"
            className="tw:h-3.5 tw:w-full"
          />
        </div>
      ))}
    </div>
  );
};

/** Taji: what a row's Rename and Delete do, each settling once the chat's owner has; `agent` names who keeps the chats. */
export const ThreadActions = createContext<{
  agent: string;
  rename: (id: string, title: string) => Promise<void>;
  remove: (id: string) => Promise<void>;
} | null>(null);

// Taji: Rename in place and Delete asked first, beside the title; no archive, which the agent does not keep.
export const ThreadListItem: FC = () => {
  const isRunning = useAuiState((s) => s.threadListItem.isRunning);
  const title = useAuiState((s) => s.threadListItem.title);
  const id = useAuiState((s) => s.threadListItem.id);
  const actions = useContext(ThreadActions);
  const [at, setAt] = useState<"rename" | "delete" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const act = (run: () => Promise<void>) =>
    run().then(
      () => setAt(null),
      (failed: Error) => setError(failed.message),
    );
  const open = (next: "rename" | "delete" | null) => {
    setError(null);
    setAt(next);
  };
  const said = error && (
    <p data-slot="aui_thread-list-item-error" className="tw:text-destructive tw:px-2.5 tw:pb-1 tw:text-xs">
      {error}
    </p>
  );

  if (at === "rename")
    return (
      <form
        data-slot="aui_thread-list-item-rename"
        className="tw:flex tw:flex-col"
        onSubmit={(event) => {
          event.preventDefault();
          // An unchanged title stores nothing; an emptied one clears the user's back to the agent's.
          const named = String(new FormData(event.currentTarget).get("title") ?? "").trim();
          if (named === (title ?? "").trim()) open(null);
          else if (actions) void act(() => actions.rename(id, named));
        }}
      >
        <Input
          name="title"
          autoFocus
          defaultValue={title ?? ""}
          aria-label="Chat title"
          placeholder="Untitled chat"
          className="tw:h-8 tw:text-sm tw:selection:bg-[var(--accent-soft)]"
          onFocus={(event) => event.currentTarget.select()}
          onBlur={() => open(null)}
          onKeyDown={(event) => {
            if (event.key !== "Escape") return;
            event.stopPropagation();
            open(null);
          }}
        />
        {said}
      </form>
    );

  if (at === "delete")
    return (
      <div data-slot="aui_thread-list-item-delete" className="tw:flex tw:flex-col tw:gap-1 tw:rounded-md tw:bg-muted tw:px-2.5 tw:py-2">
        <p className="tw:truncate tw:text-sm">{title || "Untitled chat"}</p>
        <p className="tw:text-muted-foreground tw:text-xs">Deletes the chat from {actions?.agent ?? "the agent"} too.</p>
        <div className="tw:flex tw:gap-1">
          <Button variant="destructive" size="sm" onClick={() => actions && void act(() => actions.remove(id))}>
            Delete
          </Button>
          <Button variant="ghost" size="sm" autoFocus onClick={() => open(null)}>
            Cancel
          </Button>
        </div>
        {said}
      </div>
    );

  return (
    <ThreadListItemPrimitive.Root
      data-slot="aui_thread-list-item"
      className="tw:group tw:hover:bg-muted tw:focus-visible:bg-muted tw:data-active:bg-muted tw:has-focus-visible:bg-muted tw:relative tw:flex tw:h-8 tw:items-center tw:rounded-md tw:transition-colors tw:focus-visible:outline-none"
    >
      <ThreadListItemPrimitive.Trigger
        data-slot="aui_thread-list-item-trigger"
        className="tw:focus-visible:ring-ring/50 tw:flex tw:h-full tw:min-w-0 tw:flex-1 tw:items-center tw:rounded-md tw:px-2.5 tw:text-start tw:text-sm tw:outline-none tw:focus-visible:ring-1"
      >
        {isRunning && (
          <Loader2Icon
            aria-hidden
            data-slot="aui_thread-list-item-running"
            className="tw:text-muted-foreground tw:me-1.5 tw:size-3.5 tw:shrink-0 tw:animate-spin"
          />
        )}
        <span
          data-slot="aui_thread-list-item-title"
          className="tw:min-w-0 tw:flex-1 tw:truncate"
        >
          <ThreadListItemPrimitive.Title fallback="Untitled chat" />
        </span>
        {isRunning && <span className="tw:sr-only">Running</span>}
      </ThreadListItemPrimitive.Trigger>
      {actions && (
      <div className="tw:flex tw:shrink-0 tw:pe-1 tw:opacity-0 tw:group-hover:opacity-100 tw:group-has-focus-visible:opacity-100">
        <Button variant="ghost" size="icon-xs" aria-label="Rename chat" title="Rename" onClick={() => open("rename")}>
          <PencilIcon />
        </Button>
        <Button variant="ghost" size="icon-xs" aria-label="Delete chat" title="Delete" onClick={() => open("delete")}>
          <Trash2Icon />
        </Button>
      </div>
      )}
    </ThreadListItemPrimitive.Root>
  );
};
