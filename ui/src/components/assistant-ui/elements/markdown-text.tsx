"use client";

import "@assistant-ui/react-markdown/styles/dot.css";

import {
  type CodeHeaderProps,
  MarkdownTextPrimitive,
  type MarkdownTextPrimitiveProps,
  memoizeMarkdownComponents,
  useIsMarkdownCodeBlock,
} from "@assistant-ui/react-markdown";
import remarkGfm from "remark-gfm";
import { type FC, memo, type PropsWithChildren, useDeferredValue, useMemo, useRef, useState } from "react";
import { INTERNAL, TextMessagePartProvider, type TextMessagePartProps, useMessagePartText } from "@assistant-ui/react";
import { CheckIcon, CopyIcon } from "lucide-react";

import { TooltipIconButton } from "@/components/assistant-ui/elements/tooltip-icon-button";
import { useCopyToClipboard } from "@/hooks/use-copy-to-clipboard";
import { cn } from "@/lib/utils";

type MarkdownTextProps = Partial<TextMessagePartProps> & {
  components?: Parameters<typeof memoizeMarkdownComponents>[0];
  componentsByLanguage?: MarkdownTextPrimitiveProps["componentsByLanguage"];
};

const useShallowStable = <T extends Record<string, unknown> | undefined>(
  value: T,
): T => {
  const ref = useRef(value);
  if (value !== ref.current) {
    const prev = ref.current;
    const stable =
      value !== undefined &&
      prev !== undefined &&
      Object.keys(prev).length === Object.keys(value).length &&
      Object.keys(value).every((key) => prev[key] === value[key]);
    if (!stable) ref.current = value;
  }
  return ref.current;
};

const { useSmooth, useSmoothStatus, withSmoothContextProvider } = INTERNAL;

/** Taji: a line whose meaning reaches back over the blocks before it: a link's or footnote's definition, HTML. */
const REACHES = /^[\s>*+\-\d.)]*(\[[^\]]+\]:|<[!?/a-z])/i;
const ITEM = /^ {0,3}([-*+]|\d{1,9}[.)])(\s|$)/;

/** Taji: markdown's top-level blocks, cut at a blank line outside a fence and a list, so an earlier one never changes as
 *  the text grows. One block where a line reaches back; where in doubt two blocks stay one, which draws the same. */
export function blocksOf(text: string): string[] {
  const blocks: string[] = [];
  let block: string[] = [];
  let fence = "";
  let list = false;
  let blank = false;
  for (const line of text.split("\n")) {
    if (!fence && REACHES.test(line)) return [text];
    if (blank && !fence && /^\S/.test(line) && !(list && ITEM.test(line))) {
      blocks.push(block.join("\n"));
      block = [];
      list = false;
    }
    blank = !line.trim();
    if (!fence && ITEM.test(line)) list = true;
    const [, indent, mark, rest] = /^(\s*)(`{3,}|~{3,})(.*)$/.exec(line) ?? [];
    if (mark && (list || indent!.length < 4)) {
      if (!fence) fence = mark;
      else if (mark.startsWith(fence) && !rest!.trim()) fence = "";
    }
    block.push(line);
  }
  return [...blocks, block.join("\n")];
}

const PLUGINS = [remarkGfm];
const Bare: FC<PropsWithChildren> = ({ children }) => children;

type Drawing = Pick<MarkdownTextPrimitiveProps, "components" | "componentsByLanguage">;

/** Taji: one block, parsed again only when its own text moves. */
const Block = memo(({ text, ...drawing }: Drawing & { text: string }) => (
  <TextMessagePartProvider text={text}>
    <MarkdownTextPrimitive remarkPlugins={PLUGINS} containerComponent={Bare} smooth={false} {...drawing} />
  </TextMessagePartProvider>
));

/** Taji: a text mounted whole is one block; one seen streaming is cut, only its last block parsed as it grows. */
const Blocks: FC<Drawing> = (drawing) => {
  const part = useMessagePartText();
  const [streamed] = useState(part.status.type === "running");
  const text = useDeferredValue(useSmooth(part, true).text);
  return (streamed ? blocksOf(text) : [text]).map((block, at) => <Block key={at} text={block} {...drawing} />);
};

const MarkdownBody = withSmoothContextProvider((drawing: Drawing) => (
  <div data-status={useSmoothStatus().type} className="tw:aui-md">
    <Blocks {...drawing} />
  </div>
));

const MarkdownTextImpl: FC<MarkdownTextProps> = ({
  components,
  componentsByLanguage,
}) => {
  const stableComponents = useShallowStable(components);
  const stableComponentsByLanguage = useShallowStable(componentsByLanguage);
  const markdownComponents = useMemo(() => {
    if (!stableComponents) return defaultComponents;
    return {
      ...defaultComponents,
      ...memoizeMarkdownComponents(stableComponents),
    };
  }, [stableComponents]);

  return (
    <MarkdownBody components={markdownComponents} componentsByLanguage={stableComponentsByLanguage} />
  );
};

export const MarkdownText = memo(MarkdownTextImpl);

const CodeHeader: FC<CodeHeaderProps> = ({ language, code }) => {
  const { isCopied, copyToClipboard } = useCopyToClipboard();
  const onCopy = () => {
    if (!code || isCopied) return;
    copyToClipboard(code);
  };

  return (
    <div className="tw:aui-code-header-root tw:border-border/50 tw:bg-muted/50 tw:mt-3 tw:flex tw:items-center tw:justify-between tw:rounded-t-xl tw:border tw:border-b-0 tw:px-3.5 tw:py-1.5 tw:text-xs">
      <span className="tw:aui-code-header-language tw:text-muted-foreground tw:font-medium tw:lowercase">
        {language}
      </span>
      <TooltipIconButton tooltip="Copy" onClick={onCopy}>
        {!isCopied && (
          <CopyIcon className="tw:animate-in tw:zoom-in-75 tw:fade-in tw:duration-150" />
        )}
        {isCopied && (
          <CheckIcon className="tw:animate-in tw:zoom-in-50 tw:fade-in tw:duration-200 tw:ease-out" />
        )}
      </TooltipIconButton>
    </div>
  );
};

const defaultComponents = memoizeMarkdownComponents({
  h1: ({ className, ...props }) => (
    <h1
      className={cn(
        "tw:aui-md-h1 tw:mt-5 tw:mb-2 tw:scroll-m-20 tw:text-xl tw:font-semibold tw:first:mt-0 tw:last:mb-0",
        className,
      )}
      {...props}
    />
  ),
  h2: ({ className, ...props }) => (
    <h2
      className={cn(
        "tw:aui-md-h2 tw:mt-5 tw:mb-2 tw:scroll-m-20 tw:text-lg tw:font-semibold tw:first:mt-0 tw:last:mb-0",
        className,
      )}
      {...props}
    />
  ),
  h3: ({ className, ...props }) => (
    <h3
      className={cn(
        "tw:aui-md-h3 tw:mt-4 tw:mb-1.5 tw:scroll-m-20 tw:text-base tw:font-semibold tw:first:mt-0 tw:last:mb-0",
        className,
      )}
      {...props}
    />
  ),
  h4: ({ className, ...props }) => (
    <h4
      className={cn(
        "tw:aui-md-h4 tw:mt-3.5 tw:mb-1 tw:scroll-m-20 tw:text-base tw:font-medium tw:first:mt-0 tw:last:mb-0",
        className,
      )}
      {...props}
    />
  ),
  h5: ({ className, ...props }) => (
    <h5
      className={cn(
        "tw:aui-md-h5 tw:mt-3 tw:mb-1 tw:text-sm tw:font-semibold tw:first:mt-0 tw:last:mb-0",
        className,
      )}
      {...props}
    />
  ),
  h6: ({ className, ...props }) => (
    <h6
      className={cn(
        "tw:aui-md-h6 tw:mt-3 tw:mb-1 tw:text-sm tw:font-medium tw:first:mt-0 tw:last:mb-0",
        className,
      )}
      {...props}
    />
  ),
  p: ({ className, ...props }) => (
    <p
      className={cn(
        "tw:aui-md-p tw:my-3 tw:leading-relaxed tw:first:mt-0 tw:last:mb-0",
        className,
      )}
      {...props}
    />
  ),
  a: ({ className, ...props }) => (
    <a
      className={cn(
        "tw:aui-md-a tw:text-primary tw:hover:text-primary/80 tw:underline tw:underline-offset-2",
        className,
      )}
      {...props}
    />
  ),
  blockquote: ({ className, ...props }) => (
    <blockquote
      className={cn(
        "tw:aui-md-blockquote tw:border-muted-foreground/30 tw:text-muted-foreground tw:my-3 tw:border-s-2 tw:ps-4",
        className,
      )}
      {...props}
    />
  ),
  ul: ({ className, ...props }) => (
    <ul
      className={cn(
        "tw:aui-md-ul tw:marker:text-muted-foreground tw:my-3 tw:ms-5 tw:list-disc tw:[&>li]:mt-1",
        className,
      )}
      {...props}
    />
  ),
  ol: ({ className, ...props }) => (
    <ol
      className={cn(
        "tw:aui-md-ol tw:marker:text-muted-foreground tw:my-3 tw:ms-5 tw:list-decimal tw:[&>li]:mt-1",
        className,
      )}
      {...props}
    />
  ),
  hr: ({ className, ...props }) => (
    <hr
      className={cn("tw:aui-md-hr tw:border-muted-foreground/20 tw:my-3", className)}
      {...props}
    />
  ),
  table: ({ className, ...props }) => (
    <div className="tw:aui-md-table-wrapper tw:my-3 tw:overflow-x-auto">
      <table
        className={cn(
          "tw:aui-md-table tw:w-full tw:border-separate tw:border-spacing-0",
          className,
        )}
        {...props}
      />
    </div>
  ),
  th: ({ className, ...props }) => (
    <th
      className={cn(
        "tw:aui-md-th tw:bg-muted tw:px-3 tw:py-1.5 tw:text-start tw:font-medium tw:first:rounded-ss-lg tw:last:rounded-se-lg tw:[[align=center]]:text-center tw:[[align=right]]:text-right",
        className,
      )}
      {...props}
    />
  ),
  td: ({ className, ...props }) => (
    <td
      className={cn(
        "tw:aui-md-td tw:border-muted-foreground/20 tw:border-s tw:border-b tw:px-3 tw:py-1.5 tw:text-start tw:last:border-e tw:[[align=center]]:text-center tw:[[align=right]]:text-right",
        className,
      )}
      {...props}
    />
  ),
  tr: ({ className, ...props }) => (
    <tr
      className={cn(
        "tw:aui-md-tr tw:m-0 tw:border-b tw:p-0 tw:first:border-t tw:[&:last-child>td:first-child]:rounded-es-lg tw:[&:last-child>td:last-child]:rounded-ee-lg",
        className,
      )}
      {...props}
    />
  ),
  li: ({ className, ...props }) => (
    <li className={cn("tw:aui-md-li tw:leading-relaxed", className)} {...props} />
  ),
  strong: ({ className, ...props }) => (
    <strong
      className={cn("tw:aui-md-strong tw:font-semibold", className)}
      {...props}
    />
  ),
  sup: ({ className, ...props }) => (
    <sup
      className={cn("tw:aui-md-sup tw:[&>a]:text-xs tw:[&>a]:no-underline", className)}
      {...props}
    />
  ),
  pre: ({ className, ...props }) => (
    <pre
      className={cn(
        "tw:aui-md-pre tw:border-border/50 tw:bg-muted/30 tw:overflow-x-auto tw:rounded-t-none tw:rounded-b-xl tw:border tw:border-t-0 tw:p-3.5 tw:text-[13px] tw:leading-relaxed",
        className,
      )}
      {...props}
    />
  ),
  code: function Code({ className, ...props }) {
    const isCodeBlock = useIsMarkdownCodeBlock();
    return (
      <code
        className={cn(
          !isCodeBlock &&
            "tw:aui-md-inline-code tw:bg-muted tw:rounded-md tw:px-1.5 tw:py-0.5 tw:font-mono tw:text-[0.85em]",
          className,
        )}
        {...props}
      />
    );
  },
  CodeHeader,
});
