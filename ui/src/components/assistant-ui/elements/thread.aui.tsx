"use client";

import { ThreadFollowupSuggestions } from "@/components/assistant-ui/elements/follow-up-suggestions.aui";
import { MarkdownText } from "@/components/assistant-ui/elements/markdown-text";
import {
  Reasoning,
  ReasoningContent,
  ReasoningRoot,
  ReasoningText,
  ReasoningTrigger,
} from "@/components/assistant-ui/elements/reasoning.aui";
import { ToolFallback } from "@/components/assistant-ui/elements/tool-fallback.aui";
import {
  ToolGroupContent,
  ToolGroupRoot,
  ToolGroupTrigger,
} from "@/components/assistant-ui/elements/tool-group.aui";
import { TooltipIconButton } from "@/components/assistant-ui/elements/tooltip-icon-button";
import { UserMessageAttachments } from "@/components/assistant-ui/elements/attachment.aui";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import { unquoted, useStopping } from "@/agent/composer";
import { useVoice } from "@/agent/VoiceLayer";
import {
  ActionBarPrimitive,
  AuiIf,
  type AssistantState,
  BranchPickerPrimitive,
  ComposerPrimitive,
  ErrorPrimitive,
  groupPartByType,
  MessagePrimitive,
  SuggestionPrimitive,
  ThreadPrimitive,
  type TextMessagePartComponent,
  type ToolCallMessagePartComponent,
  unstable_useTriggerPopoverRootContextOptional as useTriggerPopoverRoot,
  useAuiState,
  useThreadViewportStore,
} from "@assistant-ui/react";
import {
  ArrowDownIcon,
  AudioLinesIcon,
  CheckIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  CopyIcon,
  CornerDownLeftIcon,
  DownloadIcon,
  MicIcon,
  PencilIcon,
  PhoneIcon,
  RefreshCwIcon,
  ReplyIcon,
  SquareIcon,
  ThumbsDownIcon,
  ThumbsUpIcon,
} from "lucide-react";
import {
  createContext,
  memo,
  useContext,
  useEffect,
  type RefObject,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ComponentType,
  type FC,
  type PropsWithChildren,
} from "react";

export type ThreadGroupPart = MessagePrimitive.GroupedParts.GroupPart;

const reasoningDuration = (timing: ThreadGroupPart["timing"]) =>
  timing?.completedAt === undefined
    ? undefined
    : Math.round((timing.completedAt - timing.startedAt) / 1000);

/**
 * Optional component overrides for the thread. `AssistantMessage` and
 * `Welcome` replace whole sections; the remaining slots override how the
 * assistant message renders tool calls and part groups. Tool UIs registered
 * by name (toolkit `render`, `useAssistantDataUI`) take precedence over
 * `ToolFallback`. When `TaskGroup` is set, tool calls that carry a nested
 * conversation and have no registered UI render through it instead of the
 * tool group; without it they render like any other tool call.
 */
export type ThreadComponents = {
  AssistantMessage?: ComponentType | undefined;
  Welcome?: ComponentType | undefined;
  ToolFallback?: ToolCallMessagePartComponent | undefined;
  ToolGroup?:
    | ComponentType<PropsWithChildren<{ group: ThreadGroupPart }>>
    | undefined;
  ReasoningGroup?:
    | ComponentType<PropsWithChildren<{ group: ThreadGroupPart }>>
    | undefined;
  TaskGroup?: ComponentType<{ group: ThreadGroupPart }> | undefined;
  /** Taji: the right end of the row under the composer's box, such as the pickers and the context ring. */
  ComposerExtra?: ComponentType | undefined;
  /** Taji: in the composer's box above its input, such as the picked mentions. */
  ComposerTop?: ComponentType | undefined;
  /** Taji: a `ComposerPrimitive.TriggerPopover` over the composer, such as `@`'s. */
  ComposerTrigger?: ComponentType | undefined;
  /** Taji: above a user message's bubble and its edit, such as its mentions. */
  UserTop?: ComponentType | undefined;
  /** Taji: the left end of the row under the composer's box, such as the `+` menu. */
  ComposerStart?: ComponentType | undefined;
  /** Taji: in the composer's box above `ComposerTop`, such as the queued questions. */
  ComposerAbove?: ComponentType | undefined;
};

/** Taji: the thread's words that change as the chat does, apart from `ThreadComponents`, which every message reads. */
export type ThreadWords = {
  /** The composer's placeholder. */
  placeholder?: string | undefined;
  /** Why a past question cannot be edited now; its Edit is disabled with these words. */
  editRefused?: string | undefined;
  /** Why the composer cannot send what it holds; Send is disabled with these words. */
  sendRefused?: string | null | undefined;
};

const messageGroupBy = groupPartByType({
  reasoning: ["group-chainOfThought", "group-reasoning"],
  "tool-call": ["group-chainOfThought", "group-tool"],
  "standalone-tool-call": [],
});

type ThreadGroupKey =
  | "group-chainOfThought"
  | "group-reasoning"
  | "group-tool"
  | "group-task";

const TASK_GROUP_PATH: readonly ThreadGroupKey[] = [
  "group-chainOfThought",
  "group-task",
];

const taskAwareGroupBy = (
  part: Parameters<typeof messageGroupBy>[0],
  context?: Parameters<typeof messageGroupBy>[1],
): readonly ThreadGroupKey[] => {
  const path = messageGroupBy(part, context);
  return part.type === "tool-call" &&
    part.messages !== undefined &&
    path.length > 0 &&
    !context?.toolUIs?.[part.toolName]?.length
    ? TASK_GROUP_PATH
    : path;
};

export type ThreadProps = {
  components?: ThreadComponents | undefined;
  words?: ThreadWords | undefined;
  autoFocus?: boolean | undefined;
};

const EMPTY_COMPONENTS: ThreadComponents & ThreadWords = {};

const ThreadComponentsContext =
  createContext<ThreadComponents>(EMPTY_COMPONENTS);
const ThreadWordsContext = createContext<ThreadWords>(EMPTY_COMPONENTS);

// Startup exposes a loading placeholder thread; treat it as a new chat so
// the composer mounts centered. Loads after startup keep the docked layout.
const isNewChatView = (s: AssistantState) =>
  s.thread.messages.length === 0 &&
  (!s.thread.isLoading || s.threads.isLoading);

// A switched thread that is still fetching its history: skeleton, not welcome.
const isHistoryLoadingView = (s: AssistantState) =>
  s.thread.messages.length === 0 &&
  s.thread.isLoading &&
  !s.thread.isDisabled &&
  !s.threads.isLoading;

const ThreadHistorySkeleton: FC = () => (
  <div
    data-slot="aui_thread-history-skeleton"
    role="status"
    className="tw:animate-in tw:fade-in tw:fill-mode-both tw:flex tw:flex-col tw:gap-y-6 tw:[animation-delay:150ms] tw:[animation-duration:200ms]"
  >
    <span className="tw:sr-only">Loading conversation</span>
    <Skeleton className="tw:ml-auto tw:h-9 tw:w-2/5 tw:rounded-xl tw:motion-reduce:animate-none" />
    <div className="tw:flex tw:flex-col tw:gap-y-2">
      <Skeleton className="tw:h-4 tw:w-11/12 tw:motion-reduce:animate-none" />
      <Skeleton className="tw:h-4 tw:w-4/5 tw:motion-reduce:animate-none" />
      <Skeleton className="tw:h-4 tw:w-3/5 tw:motion-reduce:animate-none" />
    </div>
    <Skeleton className="tw:ml-auto tw:h-9 tw:w-1/3 tw:rounded-xl tw:motion-reduce:animate-none" />
    <div className="tw:flex tw:flex-col tw:gap-y-2">
      <Skeleton className="tw:h-4 tw:w-10/12 tw:motion-reduce:animate-none" />
      <Skeleton className="tw:h-4 tw:w-2/3 tw:motion-reduce:animate-none" />
    </div>
  </div>
);

export const Thread: FC<ThreadProps> = ({
  components = EMPTY_COMPONENTS,
  words = EMPTY_COMPONENTS,
  autoFocus = true,
}) => {
  const isEmpty = useAuiState(isNewChatView);
  // Taji: the field takes the focus on mount only where nothing takes keys, read once: a thread drawn while the user types
  // or keys a pane elsewhere (a pane the agent added) leaves their keys where they are; a button (the dock's, a chip that
  // showed it) takes none.
  const [focusFree] = useState(() => autoFocus && (document.activeElement === null || document.activeElement === document.body || document.activeElement.matches("button")));

  return (
    <ThreadComponentsContext.Provider value={components}>
      <ThreadWordsContext.Provider value={words}>
        <ThreadRoot isEmpty={isEmpty} autoFocus={focusFree} />
      </ThreadWordsContext.Provider>
    </ThreadComponentsContext.Provider>
  );
};

/** Taji: how far the viewport scrolls when its footer grew by `grew` px or it lost `shrank` px of its own height (the
 *  phone's sheet put back to half): all of it when the viewport was at its bottom (within 1px) just before, the footer's
 *  growth being the scroll height's; else nothing, so a reader scrolled up stays. */
export function footerFollow(view: { scrollHeight: number; scrollTop: number; clientHeight: number }, grew: number, shrank = 0): number {
  const taken = Math.max(grew, 0) + Math.max(shrank, 0);
  return taken > 0 && view.scrollHeight - Math.max(grew, 0) - view.scrollTop - (view.clientHeight + Math.max(shrank, 0)) <= 1 ? taken : 0;
}

/** Taji: whether a press on the footer cost the viewport a scroll to the bottom it was owed: it stood at its bottom
 *  before the press (assistant-ui counts a pending scroll there as at the bottom) and no longer does after. */
export function footerPressDropped(before: boolean, after: boolean): boolean {
  return before && !after;
}

/** Taji: a press on the footer (the composer's acts, the call bar) is no scroll gesture, but assistant-ui takes any press
 *  inside the viewport for one and drops the scroll to the bottom it has pending: the first, a frame after the messages
 *  arrive. A press in that frame left the thread at its top, its last reply under the footer. The press gives it back. */
const FooterPress: FC<{ footer: RefObject<HTMLDivElement | null> }> = ({ footer }) => {
  const store = useThreadViewportStore();
  useEffect(() => {
    const foot = footer.current;
    if (!foot) return;
    // Capture, so the viewport's state is read before assistant-ui's own listener on it drops the scroll.
    const pressed = () => {
      const before = store.getState().isAtBottom;
      requestAnimationFrame(() => {
        const { isAtBottom, scrollToBottom } = store.getState();
        if (footerPressDropped(before, isAtBottom)) scrollToBottom({ behavior: "instant" });
      });
    };
    foot.addEventListener("pointerdown", pressed, { capture: true, passive: true });
    foot.addEventListener("touchstart", pressed, { capture: true, passive: true });
    return () => {
      foot.removeEventListener("pointerdown", pressed, { capture: true });
      foot.removeEventListener("touchstart", pressed, { capture: true });
    };
  }, [footer, store]);
  return null;
};

/** Taji: one function for the thread's life; a new one would render every message again. */
const drawMessage = () => <ThreadMessage />;

const ThreadRoot: FC<{ isEmpty: boolean; autoFocus: boolean }> = memo(({
  isEmpty,
  autoFocus,
}) => {
  const { Welcome = ThreadWelcome } = useContext(ThreadComponentsContext);
  const viewport = useRef<HTMLDivElement>(null);
  const footer = useRef<HTMLDivElement>(null);
  // Taji: `turnAnchor="top"` leaves assistant-ui's autoScroll off, so it follows no footer growth and no shrinking of the
  // viewport, and turning autoScroll on would also follow content after a run.
  useLayoutEffect(() => {
    const view = viewport.current;
    const foot = footer.current;
    if (!view || !foot) return;
    let height = foot.offsetHeight;
    let room = view.clientHeight;
    // The footer covers the viewport's foot, so what is scrolled into view stops above it.
    view.style.scrollPaddingBottom = `${height}px`;
    const observer = new ResizeObserver(() => {
      const by = footerFollow(view, foot.offsetHeight - height, room - view.clientHeight);
      height = foot.offsetHeight;
      room = view.clientHeight;
      view.style.scrollPaddingBottom = `${height}px`;
      if (by) view.scrollBy({ top: by, behavior: "instant" });
    });
    observer.observe(foot);
    observer.observe(view);
    return () => observer.disconnect();
  }, []);

  return (
    <ThreadPrimitive.Root
      className="tw:aui-root tw:aui-thread-root tw:bg-background tw:@container tw:flex tw:h-full tw:flex-col"
      style={{
        ["--thread-max-width" as string]: "44rem",
        ["--composer-radius" as string]: "1rem",
      }}
    >
      <ThreadPrimitive.Viewport
        ref={viewport}
        turnAnchor="top"
        data-slot="aui_thread-viewport"
        className="tw:relative tw:flex tw:flex-1 tw:flex-col tw:overflow-x-hidden tw:overflow-y-scroll tw:scroll-smooth"
      >
        <div
          className={cn(
            "tw:mx-auto tw:flex tw:w-full tw:max-w-(--thread-max-width) tw:flex-1 tw:flex-col tw:px-[19px] tw:pt-4",
            isEmpty && "tw:justify-center",
          )}
        >
          <AuiIf condition={isNewChatView}>
            <Welcome />
          </AuiIf>
          <AuiIf condition={isHistoryLoadingView}>
            <ThreadHistorySkeleton />
          </AuiIf>

          <ThreadLoadEarlier />

          <div
            data-slot="aui_message-group"
            className="tw:mb-14 tw:flex tw:flex-col tw:gap-y-6 tw:empty:hidden"
          >
            <ThreadPrimitive.Messages>{drawMessage}</ThreadPrimitive.Messages>
          </div>

          <ThreadPrimitive.ViewportFooter
            ref={footer}
            data-slot="aui_thread-viewport-footer"
            className={cn(
              "tw:aui-thread-viewport-footer tw:bg-background tw:flex tw:flex-col tw:gap-4 tw:overflow-visible tw:pb-2",
              !isEmpty &&
                "tw:sticky tw:bottom-0 tw:mt-auto tw:rounded-t-(--r-composer)",
            )}
          >
            <FooterPress footer={footer} />
            <ThreadScrollToBottom />
            <ThreadFollowupSuggestions />
            <Composer autoFocus={autoFocus} />
            <AuiIf condition={(s) => isNewChatView(s) && s.composer.isEmpty}>
              <ThreadSuggestions />
            </AuiIf>
          </ThreadPrimitive.ViewportFooter>
        </div>
      </ThreadPrimitive.Viewport>
    </ThreadPrimitive.Root>
  );
});

const ThreadMessage: FC = () => {
  const { AssistantMessage: AssistantMessageComponent = AssistantMessage } =
    useContext(ThreadComponentsContext);
  const role = useAuiState((s) => s.message.role);
  const isSpoken = useAuiState((s) => s.message.metadata.modality === "voice");

  if (isSpoken) return <SpokenMessage />;
  if (role === "user") return <UserMessage />;
  return <AssistantMessageComponent />;
};

type VoiceRunPosition = "single" | "start" | "middle" | "end";

const useVoiceRunPosition = (): VoiceRunPosition =>
  useAuiState((s) => {
    const before =
      s.thread.messages[s.message.index - 1]?.metadata.modality === "voice";
    const after =
      s.thread.messages[s.message.index + 1]?.metadata.modality === "voice";
    if (before) return after ? "middle" : "end";
    return after ? "start" : "single";
  });

/** Your words, a reply's quote drawn as a quiet line over them rather than as the blockquote the agent reads. */
const UserText: TextMessagePartComponent = ({ text }) => {
  const { quote, body } = unquoted(text);
  return (
    <>
      {quote !== null && (
        <span className="cp-quote-sent" data-eid="agent.quote.sent">
          <ReplyIcon size={16} strokeWidth={1.75} aria-hidden="true" />
          <span className="cp-quote-text">{`\u201c${quote}\u201d`}</span>
        </span>
      )}
      <span className="tw:whitespace-pre-wrap">{body}</span>
    </>
  );
};

const SpokenText: TextMessagePartComponent = ({ text }) => (
  <p className="tw:aui-spoken-message-text tw:m-0">{text}</p>
);

const SpokenMessage: FC = () => {
  const role = useAuiState((s) => s.message.role);
  const position = useVoiceRunPosition();
  const isSpeaking = useAuiState(
    (s) =>
      s.message.role === "assistant" && s.message.status?.type === "running",
  );
  const opensExchange = position === "start" || position === "single";

  return (
    <MessagePrimitive.Root
      data-slot="aui_spoken-message-root"
      data-role={role}
      data-voice-run={position}
      className={cn(
        "tw:aui-spoken-message tw:bg-muted/40 tw:mx-2 tw:px-3 tw:py-1.5",
        position === "single" && "tw:rounded-xl tw:py-2",
        position === "start" && "tw:rounded-t-xl tw:pt-2",
        position === "middle" && "tw:-mt-6",
        position === "end" && "tw:-mt-6 tw:rounded-b-xl tw:pb-2",
      )}
    >
      {opensExchange && (
        <div
          data-slot="aui_spoken-exchange-header"
          className="tw:text-muted-foreground tw:mb-1.5 tw:flex tw:items-center tw:gap-1.5 tw:text-xs"
        >
          <PhoneIcon className="tw:size-3" aria-hidden />
          <span>Voice conversation</span>
        </div>
      )}
      <div
        data-slot="aui_spoken-message-content"
        className="tw:text-foreground tw:flex tw:items-start tw:gap-2 tw:text-sm tw:leading-relaxed"
      >
        <span className="tw:text-muted-foreground tw:mt-1 tw:shrink-0" aria-hidden>
          {role === "user" ? (
            <MicIcon className="tw:size-3.5" />
          ) : (
            <AudioLinesIcon className="tw:size-3.5" />
          )}
        </span>
        <span className="tw:sr-only">
          {role === "user" ? "You said" : "Assistant said"}
        </span>
        <div className="tw:min-w-0 tw:flex-1 tw:wrap-break-word">
          <MessagePrimitive.Parts components={{ Text: SpokenText }} />
          {isSpeaking && (
            <span
              data-slot="aui_spoken-message-indicator"
              role="status"
              className="tw:text-muted-foreground tw:ms-1 tw:animate-pulse tw:font-sans"
              aria-label="Assistant is speaking"
            >
              ●
            </span>
          )}
        </div>
        <SpokenActionBar />
      </div>
    </MessagePrimitive.Root>
  );
};

const SpokenActionBar: FC = () => {
  return (
    <ActionBarPrimitive.Root
      hideWhenRunning
      autohide="always"
      className="tw:aui-spoken-action-bar tw:text-muted-foreground tw:flex tw:shrink-0 tw:gap-1"
    >
      <ActionBarPrimitive.Copy render={<TooltipIconButton tooltip="Copy" className="tw:size-6" />}><AuiIf condition={(s) => s.message.isCopied}>
                      <CheckIcon className="tw:animate-in tw:zoom-in-50 tw:fade-in tw:duration-200 tw:ease-out" />
                    </AuiIf><AuiIf condition={(s) => !s.message.isCopied}>
                      <CopyIcon className="tw:animate-in tw:zoom-in-75 tw:fade-in tw:duration-150" />
                    </AuiIf></ActionBarPrimitive.Copy>
    </ActionBarPrimitive.Root>
  );
};

const FOCUSABLE_SELECTOR =
  "a[href], button:not([disabled]), input:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1']):not([disabled])";

const nextFocusable = (start: Element) => {
  for (
    let element = start.nextElementSibling;
    element;
    element = element.nextElementSibling
  ) {
    const target = element.matches(FOCUSABLE_SELECTOR)
      ? element
      : element.querySelector(FOCUSABLE_SELECTOR);
    if (target instanceof HTMLElement) return target;
  }
  return null;
};

const ThreadLoadEarlier: FC = () => {
  const visible = useAuiState(
    (s) => s.thread.hasEarlier || s.thread.isLoadingEarlier,
  );
  const loading = useAuiState((s) => s.thread.isLoadingEarlier);
  const slotRef = useRef<HTMLDivElement>(null);
  const focusedRef = useRef<Element | null>(null);

  // The last page removes the button; a keyboard user on it continues from the
  // next control in tab order rather than from the document body.
  useLayoutEffect(() => {
    const focused = focusedRef.current;
    const slot = slotRef.current;
    if (visible || !focused || focused.isConnected || !slot) return;
    focusedRef.current = null;
    const active = document.activeElement;
    if (active && active !== document.body) return;
    nextFocusable(slot)?.focus();
  }, [visible]);

  return (
    <div
      ref={slotRef}
      className="tw:contents"
      onFocus={(event) => {
        focusedRef.current = event.target;
      }}
    >
      <span role="status" className="tw:sr-only">
        {loading ? "Loading earlier messages" : ""}
      </span>
      {visible && (
        <ThreadPrimitive.LoadEarlier render={<Button variant="ghost" size="sm" data-slot="aui_thread-load-earlier" className="tw:aui-thread-load-earlier tw:text-muted-foreground tw:mb-6 tw:self-center tw:rounded-full" />}><span
                            className={cn(loading && "tw:shimmer tw:motion-reduce:animate-none")}
                          >
                            {loading ? "Loading earlier messages" : "Load earlier messages"}
                          </span></ThreadPrimitive.LoadEarlier>
      )}
    </div>
  );
};

const ThreadScrollToBottom: FC = () => {
  return (
    <ThreadPrimitive.ScrollToBottom render={<TooltipIconButton tooltip="Scroll to bottom" variant="outline" className="tw:aui-thread-scroll-to-bottom tw:dark:border-border tw:dark:bg-background tw:dark:hover:bg-accent tw:absolute tw:-top-12 tw:z-10 tw:self-center tw:rounded-full tw:p-4 tw:disabled:invisible" />}><ArrowDownIcon /></ThreadPrimitive.ScrollToBottom>
  );
};

const ThreadWelcome: FC = () => {
  return (
    <div className="tw:aui-thread-welcome-root tw:mb-6 tw:flex tw:flex-col tw:px-2">
      <p className="tw:aui-thread-welcome-message-inner tw:fade-in tw:slide-in-from-bottom-1 tw:animate-in tw:fill-mode-both tw:text-2xl tw:font-medium tw:tracking-tight tw:duration-200">
        How can I help you today?
      </p>
    </div>
  );
};

const ThreadSuggestions: FC = () => {
  return (
    <div className="tw:aui-thread-welcome-suggestions tw:flex tw:w-full tw:flex-col">
      <ThreadPrimitive.Suggestions>
        {() => <ThreadSuggestionItem />}
      </ThreadPrimitive.Suggestions>
    </div>
  );
};

const ThreadSuggestionItem: FC = () => {
  return (
    <div className="tw:aui-thread-welcome-suggestion-display tw:fade-in tw:slide-in-from-bottom-2 tw:animate-in tw:fill-mode-both tw:duration-200">
      <SuggestionPrimitive.Trigger send render={<button type="button" className="tw:aui-thread-welcome-suggestion tw:group tw:hover:bg-foreground/[0.03] tw:focus-visible:ring-ring/50 tw:flex tw:w-full tw:items-baseline tw:gap-2.5 tw:rounded-md tw:px-2 tw:py-2 tw:text-start tw:text-sm tw:transition-colors tw:outline-none tw:focus-visible:ring-1 tw:motion-reduce:transition-none" />}><span
                      aria-hidden
                      className="tw:text-muted-foreground/60 tw:group-hover:text-foreground tw:font-mono tw:text-xs tw:transition-colors tw:motion-reduce:transition-none"
                    >
                      {">"}
                    </span><span className="tw:min-w-0 tw:flex-1 tw:truncate">
                      <SuggestionPrimitive.Title className="tw:aui-thread-welcome-suggestion-text-1 tw:text-foreground" />{" "}
                      <SuggestionPrimitive.Description className="tw:aui-thread-welcome-suggestion-text-2 tw:text-muted-foreground tw:empty:hidden" />
                    </span></SuggestionPrimitive.Trigger>
    </div>
  );
};

/** Taji: the thread's one composer, in two tiers. The box: the queue and the chips over the field, Send inside at the
 *  field's last line. The row under it: the start slot, the note (dropped where the row cannot hold it beside the
 *  controls), the pickers. The conversation's foot draws it inside `Thread`; the window's (`shell/Prompt.tsx`) draws it
 *  alone, handing it the slots `Thread` would (`components`). */
export const Composer: FC<{ autoFocus?: boolean; components?: ThreadComponents & ThreadWords }> = ({ components, ...props }) =>
  components ? (
    <ThreadComponentsContext.Provider value={components}>
      <ThreadWordsContext.Provider value={components}>
        <ComposerForm {...props} />
      </ThreadWordsContext.Provider>
    </ThreadComponentsContext.Provider>
  ) : (
    <ComposerForm {...props} />
  );

/** Taji: `/` and `@` open a list this input owns; the kit marks it with aria-controls and -activedescendant while it is open, none of them allowed on a plain textbox. A combobox requires aria-expanded, which the kit no longer sets: this input says whether a list is open. */
const ComposerInput: FC<{ placeholder: string; autoFocus: boolean; focusOnRunStart: boolean }> = ({ placeholder, autoFocus, focusOnRunStart }) => {
  const popovers = useTriggerPopoverRoot();
  const open = useSyncExternalStore(popovers?.subscribeAria ?? noopSubscribe, () => popovers?.getActiveAria() != null);
  return (
    <ComposerPrimitive.Input
      placeholder={placeholder}
      className="tw:aui-composer-input tw:caret-primary tw:placeholder:text-muted-foreground tw:max-h-48 tw:min-h-8 tw:min-w-0 tw:flex-1 tw:resize-none tw:bg-transparent tw:py-1 tw:ps-2.5 tw:text-(length:--fs-page-line) tw:leading-6 tw:outline-none"
      rows={1}
      autoFocus={autoFocus}
      // Taji: while voice is on, a run's start leaves the focus where it is: the user may be keying the chart while they talk.
      unstable_focusOnRunStart={focusOnRunStart}
      enterKeyHint="send"
      aria-label="Message input"
      role="combobox"
      aria-autocomplete="list"
      aria-expanded={open}
    />
  );
};

const noopSubscribe = () => () => {};

const ComposerForm: FC<{ autoFocus?: boolean }> = ({ autoFocus = false }) => {
  const { ComposerTop, ComposerTrigger, ComposerAbove, ComposerStart, ComposerExtra } = useContext(ThreadComponentsContext);
  const { placeholder = "Send a message..." } = useContext(ThreadWordsContext);
  const voicing = useVoice().state.at !== "off";
  return (
    <ComposerPrimitive.TriggerPopoverRoot>
    <ComposerPrimitive.Root className="tw:aui-composer-root tw:relative tw:flex tw:w-full tw:flex-col tw:gap-2 tw:[anchor-name:--composer] tw:[anchor-scope:--composer]">
      {ComposerTrigger && <ComposerTrigger />}
      <ComposerPrimitive.AttachmentDropzone data-slot="aui_composer-shell" className="tw:border-foreground/10 tw:focus-within:border-foreground/25 tw:data-[dragging=true]:border-foreground/40 tw:flex tw:w-full tw:cursor-text tw:flex-col tw:gap-2 tw:rounded-(--r-composer) tw:border tw:bg-(--composer) tw:p-[9px] tw:transition-[border-color]">
        {ComposerAbove && <ComposerAbove />}
        {ComposerTop && <ComposerTop />}
        <div className="tw:flex tw:items-end tw:gap-2">
          <ComposerInput placeholder={placeholder} autoFocus={autoFocus} focusOnRunStart={!voicing} />
          <ComposerSend />
        </div>
      </ComposerPrimitive.AttachmentDropzone>
      <div data-slot="aui_composer-row" className="tw:flex tw:min-w-0 tw:items-center tw:gap-2 tw:px-3">
        {ComposerStart && (
          <div className="tw:flex tw:shrink-0 tw:items-center">
            <ComposerStart />
          </div>
        )}
        <div className="tw:@container tw:min-w-0 tw:flex-1">
          <p className="tw:text-muted-foreground tw:text-(length:--fs-body) tw:truncate tw:text-center tw:@max-[308px]:hidden">Your agent can make mistakes. Not financial advice.</p>
        </div>
        <div className="tw:flex tw:min-w-0 tw:items-center tw:gap-2">
          {ComposerExtra && <ComposerExtra />}
          <AuiIf condition={(s) => s.thread.capabilities.dictation}>
            <AuiIf condition={(s) => s.composer.dictation == null}>
              <ComposerPrimitive.Dictate render={<TooltipIconButton tooltip="Voice input" side="bottom" type="button" variant="ghost" size="icon" className="tw:aui-composer-dictate tw:text-muted-foreground tw:hover:text-foreground tw:size-7 tw:rounded-full" aria-label="Start voice input" />}><MicIcon className="tw:aui-composer-dictate-icon tw:size-4" /></ComposerPrimitive.Dictate>
            </AuiIf>
            <AuiIf condition={(s) => s.composer.dictation != null}>
              <ComposerPrimitive.StopDictation render={<TooltipIconButton tooltip="Stop dictation" side="bottom" type="button" variant="ghost" size="icon" className="tw:aui-composer-stop-dictation tw:text-destructive tw:size-7 tw:rounded-full" aria-label="Stop voice input" />}><SquareIcon className="tw:aui-composer-stop-dictation-icon tw:size-3.5 tw:animate-pulse tw:fill-current" /></ComposerPrimitive.StopDictation>
            </AuiIf>
          </AuiIf>
        </div>
      </div>
    </ComposerPrimitive.Root>
    </ComposerPrimitive.TriggerPopoverRoot>
  );
};

/** Taji: a bare glyph in a control as tall as the field's row, so it lies on the last line's centre, its right edge on
 *  the box's inner edge: `--ink-2` with nothing to send, `--ink` with a draft or a turn to stop. */
const SEND = "tw:size-8 tw:shrink-0 tw:p-2 tw:text-foreground tw:hover:bg-transparent tw:dark:hover:bg-transparent";

const ComposerSend: FC = () => {
  useKeymap();
  const { sendRefused } = useContext(ThreadWordsContext);
  const stopping = useStopping();
  // The stop control only cancels the send while no run it could stop is going.
  const isSending = useAuiState(
    (s) =>
      s.composer.submission !== undefined &&
      !(s.thread.isRunning && s.thread.capabilities.cancel),
  );

  return (
    <>
      {/* Taji: from the press to the turn's end, beside Send once the stopped queue's words are back in the field. */}
      {stopping && <span role="status" data-eid="agent.stopping" className="tw:text-muted-foreground tw:shrink-0 tw:py-1 tw:pe-2 tw:leading-6">Stopping…</span>}
      {/* Taji: while a turn runs, Send takes what is typed (it steers the turn); Stop only while the composer is empty. */}
      <AuiIf
        condition={(s) =>
          !(s.composer.canCancel && s.composer.isEmpty) ||
          (s.thread.voice !== undefined &&
            s.composer.submission === undefined)
        }
      >
        {sendRefused ? (
          <Button type="button" variant="ghost" size="icon" className={cn("tw:aui-composer-send", SEND, "tw:opacity-40 tw:cursor-not-allowed")} aria-label="Send message" aria-disabled="true" data-tip={sendRefused} data-eid="agent.send.refused" onClick={(event) => event.preventDefault()}><CornerDownLeftIcon className="tw:aui-composer-send-icon tw:size-4" /></Button>
        ) : (
        <ComposerPrimitive.Send render={<TooltipIconButton tooltip="Send message" side="bottom" type="button" className={cn("tw:aui-composer-send", SEND, "tw:disabled:text-muted-foreground tw:disabled:opacity-100")} aria-label="Send message" />}><CornerDownLeftIcon className="tw:aui-composer-send-icon tw:size-4" /></ComposerPrimitive.Send>
        )}
      </AuiIf>
      <AuiIf
        condition={(s) =>
          !stopping &&
          s.composer.canCancel &&
          s.composer.isEmpty &&
          (s.thread.voice === undefined ||
            s.composer.submission !== undefined)
        }
      >
        <ComposerPrimitive.Cancel render={<Button type="button" variant="ghost" size="icon" className={cn("tw:aui-composer-cancel", SEND)} aria-label={isSending ? "Cancel sending" : "Stop generating"} data-tip={isSending ? "Cancel sending" : "Stop generating"} {...tipKeys("stopTurn")} />}><SquareIcon className="tw:aui-composer-cancel-icon tw:size-3.5 tw:fill-current" /></ComposerPrimitive.Cancel>
      </AuiIf>
    </>
  );
};

const MessageError: FC = () => {
  return (
    <MessagePrimitive.Error>
      <ErrorPrimitive.Root className="tw:aui-message-error-root tw:border-destructive tw:bg-destructive/10 tw:text-destructive tw:dark:bg-destructive/5 tw:mt-2 tw:rounded-md tw:border tw:p-3 tw:text-sm">
        <ErrorPrimitive.Message className="tw:aui-message-error-message tw:line-clamp-2" />
      </ErrorPrimitive.Root>
    </MessagePrimitive.Error>
  );
};

const AssistantMessage: FC = () => {
  const {
    ToolFallback: ToolFallbackComponent = ToolFallback,
    ToolGroup,
    ReasoningGroup,
    TaskGroup: TaskGroupComponent,
  } = useContext(ThreadComponentsContext);
  const groupBy = TaskGroupComponent ? taskAwareGroupBy : messageGroupBy;

  const ACTION_BAR_PT = "pt-1.5";
  // Keep the action bar inside the contained root's paint box, then cancel its reserved space in flow.
  const ACTION_BAR_HEIGHT = `min-h-7.5 ${ACTION_BAR_PT}`;

  return (
    // Taji: omit content-visibility:auto so WebKit measures messages before initial scroll-to-bottom under turnAnchor="top".
    <MessagePrimitive.Root
      data-slot="aui_assistant-message-root"
      data-role="assistant"
      className="tw:fade-in tw:slide-in-from-bottom-1 tw:animate-in tw:relative tw:-mb-7.5 tw:pb-7.5 tw:duration-150"
    >
      <div
        data-slot="aui_assistant-message-content"
        className="tw:text-foreground tw:px-2 tw:leading-relaxed tw:wrap-break-word"
      >
        <MessagePrimitive.GroupedParts groupBy={groupBy}>
          {({ part, children }) => {
            switch (part.type) {
              case "group-chainOfThought":
                return <div data-slot="aui_chain-of-thought">{children}</div>;
              case "group-task":
                return TaskGroupComponent ? (
                  <TaskGroupComponent group={part} />
                ) : null;
              case "group-tool":
                if (ToolGroup) {
                  return <ToolGroup group={part}>{children}</ToolGroup>;
                }
                return (
                  <ToolGroupRoot variant="ghost">
                    <ToolGroupTrigger
                      count={part.indices.length}
                      active={part.status.type === "running"}
                    />
                    <ToolGroupContent>{children}</ToolGroupContent>
                  </ToolGroupRoot>
                );
              case "group-reasoning": {
                if (ReasoningGroup) {
                  return (
                    <ReasoningGroup group={part}>{children}</ReasoningGroup>
                  );
                }
                const running = part.status.type === "running";
                return (
                  <ReasoningRoot streaming={running}>
                    <ReasoningTrigger
                      active={running}
                      duration={reasoningDuration(part.timing)}
                    />
                    <ReasoningContent aria-busy={running}>
                      <ReasoningText>{children}</ReasoningText>
                    </ReasoningContent>
                  </ReasoningRoot>
                );
              }
              case "text":
                return <MarkdownText />;
              case "reasoning":
                return <Reasoning {...part} />;
              case "tool-call":
                return part.toolUI ?? <ToolFallbackComponent {...part} />;
              case "data":
                return part.dataRendererUI;
              case "indicator":
                return (
                  <span
                    data-slot="aui_assistant-message-indicator"
                    className="tw:animate-pulse tw:font-sans"
                    aria-label="Assistant is working"
                  >
                    {"●"}
                  </span>
                );
              default:
                return null;
            }
          }}
        </MessagePrimitive.GroupedParts>
        <MessageError />
      </div>

      <div
        data-slot="aui_assistant-message-footer"
        className={cn("tw:ms-2 tw:flex tw:items-center", ACTION_BAR_HEIGHT)}
      >
        <BranchPicker />
        <AssistantActionBar />
      </div>
    </MessagePrimitive.Root>
  );
};

const AssistantActionBar: FC = () => {
  return (
    <ActionBarPrimitive.Root
      hideWhenRunning
      autohide="not-last"
      className="tw:aui-assistant-action-bar-root tw:text-muted-foreground tw:animate-in tw:fade-in tw:col-start-3 tw:row-start-2 tw:-ms-1 tw:flex tw:gap-1 tw:duration-200"
    >
      <ActionBarPrimitive.Copy render={<TooltipIconButton tooltip="Copy" />}><AuiIf condition={(s) => s.message.isCopied}>
                      <CheckIcon className="tw:animate-in tw:zoom-in-50 tw:fade-in tw:duration-200 tw:ease-out" />
                    </AuiIf><AuiIf condition={(s) => !s.message.isCopied}>
                      <CopyIcon className="tw:animate-in tw:zoom-in-75 tw:fade-in tw:duration-150" />
                    </AuiIf></ActionBarPrimitive.Copy>
      <AuiIf condition={(s) => s.thread.capabilities.feedback}>
        <ActionBarPrimitive.FeedbackPositive render={<TooltipIconButton tooltip="Helpful" className="tw:data-[submitted=true]:bg-accent tw:data-[submitted=true]:text-accent-foreground" />}><ThumbsUpIcon /></ActionBarPrimitive.FeedbackPositive>
        <ActionBarPrimitive.FeedbackNegative render={<TooltipIconButton tooltip="Not helpful" className="tw:data-[submitted=true]:bg-accent tw:data-[submitted=true]:text-accent-foreground" />}><ThumbsDownIcon /></ActionBarPrimitive.FeedbackNegative>
      </AuiIf>
      {/* Taji: Retry resends the last question, so only the last answer offers it. */}
      <AuiIf condition={(s) => s.message.isLast}>
        <ActionBarPrimitive.Reload render={<TooltipIconButton tooltip="Refresh" />}><RefreshCwIcon /></ActionBarPrimitive.Reload>
      </AuiIf>
      <ActionBarPrimitive.ExportMarkdown render={<TooltipIconButton tooltip="Export as Markdown" />}><DownloadIcon /></ActionBarPrimitive.ExportMarkdown>
    </ActionBarPrimitive.Root>
  );
};

const UserMessage: FC = () => {
  const { UserTop } = useContext(ThreadComponentsContext);
  const editing = useAuiState((s) => s.message.composer.isEditing);
  const pending = useAuiState(isPending);
  if (editing) return <EditComposer />;
  return (
    <MessagePrimitive.Root
      data-slot="aui_user-message-root"
      className="tw:fade-in tw:slide-in-from-bottom-1 tw:animate-in tw:grid tw:auto-rows-auto tw:grid-cols-[minmax(72px,1fr)_auto] tw:content-start tw:gap-y-2 tw:px-2 tw:duration-150 tw:[&:where(>*)]:col-start-2"
      data-role="user"
    >
      <div className="tw:aui-user-message-content-wrapper tw:relative tw:col-start-2 tw:min-w-0">
        {UserTop && <UserTop />}
        <UserMessageAttachments />
        <div data-pending={pending || undefined} className="tw:aui-user-message-content tw:peer tw:bg-muted tw:text-foreground tw:data-pending:text-muted-foreground tw:rounded-(--composer-radius) tw:px-4 tw:py-2 tw:wrap-break-word tw:empty:hidden">
          <MessagePrimitive.Parts components={{ Text: UserText }} />
        </div>
        <div className="tw:aui-user-action-bar-wrapper tw:absolute tw:top-1/2 tw:left-0 tw:-translate-x-full tw:-translate-y-1/2 tw:pe-2">
          <UserActionBar />
        </div>
      </div>

      <BranchPicker
        data-slot="aui_user-branch-picker"
        className="tw:col-span-full tw:col-start-1 tw:-me-1 tw:justify-end"
      />
    </MessagePrimitive.Root>
  );
};

/** Taji: a question sent and not on the stream yet (`Chat.tsx`). */
const isPending = (s: AssistantState) => s.message.metadata.custom.pending === true;

/** Taji: the agent forks a chat only between turns. */
const EDIT_WAITS = "Wait for the answer, or stop it, to edit a question";

const UserActionBar: FC = () => {
  const { editRefused } = useContext(ThreadWordsContext);
  const running = useAuiState((s) => s.thread.isRunning);
  const pending = useAuiState(isPending);
  const refused = pending ? "Sending…" : running ? EDIT_WAITS : editRefused;
  return (
    <ActionBarPrimitive.Root
      autohide="not-last"
      className="tw:aui-user-action-bar-root tw:flex tw:flex-col tw:items-end"
    >
      {refused ? (
        <TooltipIconButton tooltip={refused} aria-disabled="true" data-eid="agent.edit" className="tw:aui-user-action-edit tw:opacity-40 tw:cursor-not-allowed" onClick={(event) => event.preventDefault()}>
          <PencilIcon />
        </TooltipIconButton>
      ) : (
        <ActionBarPrimitive.Edit render={<TooltipIconButton tooltip="Edit" data-eid="agent.edit" className="tw:aui-user-action-edit" />}>
          <PencilIcon />
        </ActionBarPrimitive.Edit>
      )}
    </ActionBarPrimitive.Root>
  );
};

/** Taji: a past question edited in place; Enter sends it, Esc cancels. */
const EditComposer: FC = () => {
  const { UserTop } = useContext(ThreadComponentsContext);
  return (
    <MessagePrimitive.Root data-slot="aui_edit-composer-wrapper" className="tw:mx-auto tw:flex tw:w-full tw:max-w-(--thread-max-width) tw:flex-col tw:px-2">
      {UserTop && <UserTop />}
      <ComposerPrimitive.Root data-eid="agent.edit.composer" className="tw:aui-edit-composer-root tw:bg-muted tw:ms-auto tw:flex tw:w-full tw:max-w-[85%] tw:flex-col tw:rounded-(--composer-radius)">
        <ComposerPrimitive.Input
          className="tw:aui-edit-composer-input tw:text-foreground tw:min-h-14 tw:w-full tw:resize-none tw:bg-transparent tw:p-4 tw:text-sm tw:outline-none"
          aria-label="Edit the question"
          autoFocus
        />
        <div className="tw:aui-edit-composer-footer tw:mx-3 tw:mb-3 tw:flex tw:items-center tw:gap-2 tw:self-end">
          <ComposerPrimitive.Cancel render={<Button variant="ghost" size="sm" />}>Cancel</ComposerPrimitive.Cancel>
          <ComposerPrimitive.Send render={<Button size="sm" />}>Send</ComposerPrimitive.Send>
        </div>
      </ComposerPrimitive.Root>
    </MessagePrimitive.Root>
  );
};

const BranchPicker: FC<BranchPickerPrimitive.Root.Props> = ({
  className,
  ...rest
}) => {
  return (
    <BranchPickerPrimitive.Root
      hideWhenSingleBranch
      className={cn(
        "tw:aui-branch-picker-root tw:text-muted-foreground tw:-ms-2 tw:me-2 tw:inline-flex tw:items-center tw:text-xs",
        className,
      )}
      {...rest}
    >
      <BranchPickerPrimitive.Previous render={<TooltipIconButton tooltip="Previous" />}><ChevronLeftIcon /></BranchPickerPrimitive.Previous>
      <span className="tw:aui-branch-picker-state tw:font-medium">
        <BranchPickerPrimitive.Number /> / <BranchPickerPrimitive.Count />
      </span>
      <BranchPickerPrimitive.Next render={<TooltipIconButton tooltip="Next" />}><ChevronRightIcon /></BranchPickerPrimitive.Next>
    </BranchPickerPrimitive.Root>
  );
};
