// A sentence with served figures in it, each printed where the words name it in braces.
import { Fragment } from "react";
import { OffChip } from "@taji/kit/ui/DelayedChip";
import Tick from "@taji/kit/ui/Tick";
import Tipped from "@taji/kit/ui/Tipped";
import { decimalNumber, useDisplayTz } from "../../index";
import { wordsOf, type Format } from "./figures";
import { Figures, figureText, isSize, Joined, whyOf, type Binding, type useFigure } from "./parts";

type Named = { value: Binding; format?: Format };

/** One figure as its column serves it, an ellipsis until the words it stands in are the ones answered; one with no value says so in brackets, the kernel's reason its tip: a dash could read as true. */
function Printed({ value, format, figure }: Named & { figure: ReturnType<typeof useFigure> }) {
  const text = figureText(figure, value.column, format, useDisplayTz(), isSize(value, format));
  if (figure.pending || figure.held) return "…";
  if (text === null) return <Tipped tip={figure.error ? whyOf(figure.error) : undefined}>[no {wordsOf(value.column).toLowerCase()}]</Tipped>;
  return (
    <>
      <Tipped tip={figure.calc}>
        <Tick key={figure.item} value={decimalNumber(figure.value)}>{text}</Tick>
      </Tipped>
      {figure.lapsed !== null && <OffChip eid="view.off" lapsed why={figure.lapsed} short />}
    </>
  );
}

/** `text` as one paragraph, `{last}` in it printed as `figures.last`. A figure that moves is not announced: a streamed price would never stop talking. */
export function Words({ text, figures = {} }: { text: string; figures?: Record<string, Named> }) {
  const names = Object.keys(figures);
  // Every odd piece is what stood between braces.
  const pieces = text.split(/\{([^{}]*)\}/);
  return (
    <Joined>
      <Figures of={names.map((name) => figures[name]!.value)}>
        {(read) => (
          <p style={{ margin: 0, fontSize: "var(--fs-body)", lineHeight: "var(--lh-body)", fontVariantNumeric: "tabular-nums", color: "var(--ink)", overflowWrap: "anywhere" }} aria-busy={read.some((one) => one.pending || one.held) || undefined}>
            {pieces.map((piece, i) => {
              const at = i % 2 ? names.indexOf(piece) : -1;
              return <Fragment key={i}>{at >= 0 ? <Printed {...figures[piece]!} figure={read[at]!} /> : i % 2 ? `{${piece}}` : piece}</Fragment>;
            })}
          </p>
        )}
      </Figures>
    </Joined>
  );
}
