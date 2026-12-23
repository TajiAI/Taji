// An earnings call's transcript (`get/transcripts` with its `call`) in the right drawer the Financials opens a period's
// filing in: the company, the call and its day, then each turn in order, its speaker over what they said.
import { dayWords, providersOf, rowsOf } from "@taji/kit/filings/rows";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import { SourceMark, Unserved, useProduct, useRows, type DetailsRow } from "@taji/plugin";
import { Overlay } from "./filings/Viewer";

/** A `get/transcripts` row (`taji_brokerage::reference` `transcripts`): a turn of a call, or on a list of calls the call,
 *  its `turn`, `speaker` and `text` null. */
export type Call = { symbol: string; fiscal_year: number | null; fiscal_quarter: number | null; date: string | null; turn: number | null; speaker: string | null; text: string | null };

/** `Q3 2025 earnings call`. */
export const callName = ({ fiscal_year, fiscal_quarter }: Call) => (fiscal_year === null || fiscal_quarter === null ? "Earnings call" : `Q${fiscal_quarter} ${fiscal_year} earnings call`);

/** The turns drawn at once: at two lines each they are more than a drawer's first screen. */
const FIRST = 12;

export default function Transcript({ item, call, onClose }: { item: string; call: Call; onClose: () => void }) {
  const answer = useRows("transcripts", `${symbolsWord(item)}&call=${call.fiscal_year}Q${call.fiscal_quarter}`);
  const turns = rowsOf<Call>(answer.data).filter((row) => row.text !== null);
  const company = useProduct<DetailsRow | null>("details", symbolsWord(item)).data?.name ?? textOf(item);
  const name = `${company}, ${callName(call)}`;
  return (
    <Overlay label={name} drawer word="Earnings call" eid="financials.transcript" closeEid="financials.transcript.close" onClose={onClose}>
      <div className="fl-col">
        <div className="fl-vhead">
          <div>
            <h1 className="fl-h">{name}</h1>
            <div className="fl-meta">
              {call.date && <span>{dayWords(call.date)}</span>}
              <SourceMark eid="financials.transcript.source" product="transcripts" item={item} by={providersOf(answer.data)} plain />
            </div>
          </div>
        </div>
        {turns.length ? (
          // A tab stop, so the arrow keys read down a text that holds no control.
          <article className="fn-call" tabIndex={0} aria-label="Transcript" data-eid="financials.transcript.text">
            {turns.map((turn, i) => (
              <section key={i} className="fn-turn" data-later={i >= FIRST || undefined}>
                <h2>{turn.speaker ?? "Speaker not stated"}</h2>
                {turn.text!.split(/\n+/).map((words, k) => words.trim() && <p key={k}>{words}</p>)}
              </section>
            ))}
          </article>
        ) : answer.pending ? (
          <p className="pending-line" role="status" data-eid="financials.transcript.pending">
            Reading the call
          </p>
        ) : (
          <Unserved label="This call's transcript" product="transcripts" error={answer.error} />
        )}
      </div>
    </Overlay>
  );
}
