// The agent's proposal, or a plugin pane's staged draft, on the island: the book account's staged draft whose face names an agent actor, its figures the
// kernel's and what the agent read before staging it. Review brings the order ticket forward and Not now clears the draft
// by hand; nothing here sends. Once the draft is gone, the newest order on that account sent from an agent's draft, while it
// works, reads as one placed line, its side and quantity first, off that order's own row, so a reload or a restart keeps it.
import { groupText } from "@taji/kit/chart/instrument";
import { AccountMark } from "@taji/kit/book/AccountFace";
import { sideQty } from "@taji/kit/book/rows";
import { order as orderOf, type Order } from "@taji/kit/book/trades";
import { faced, paneWho, type TicketNode, type TicketRead } from "@taji/kit/trade/ticket";
import { Origins } from "@taji/kit/ui/Badge";
import IconAct from "@taji/kit/ui/IconAct";
import { useNode, type LinkNode } from "@taji/plugin";
import { useChainShown } from "@taji/plugin/host";
import { draftPost, useBookAccount } from "@taji/plugin/window";
import type { components } from "@taji/wire";
import { X } from "lucide-react";
import { useState } from "react";

type Orders = components["schemas"]["Orders"];
type PlacedOrder = components["schemas"]["PlacedOrder"];
type IdeaRow = components["schemas"]["IdeaRow"];
type Verdict = components["schemas"]["RouteVerdict"];
export type Proposed = { account: string; face: TicketNode; placed: null } | { account: string; face: null; placed: Order };

const FIGS = ["Quantity", "Risk to stop", "Reward to take"];

const MINUS = "−";
/** The kernel's decimal as dollars; `plus` marks a gain. */
const usd = (text: string, plus = false) => {
  const neg = text.startsWith("-");
  return `${neg ? MINUS : plus ? "+" : ""}$${groupText(neg ? text.slice(1) : text)}`;
};
const dash = (text: string | null | undefined, show: (text: string) => string = usd) => (text == null ? "—" : show(text));
/** A ratio as the kernel writes it, its minus typeset. */
const signed = (text: string) => text.replace(/^-/, MINUS);
const percent = (rate: string) => `${Math.round(Number(rate) * 100)}%`;

/** The staged row's terms in one line. */
function termsLine(row: IdeaRow): string | null {
  const { terms, at_risk, costs } = row;
  if (!terms || at_risk === null) return null;
  const { took, stopped, between, net } = terms;
  const avg = between.avg === null ? "" : ` (avg ${usd(between.avg)})`;
  const cost = costs !== null && net !== null ? ` − costs ${usd(costs)} = net ${usd(net)}` : "";
  return `${took.n} took ${usd(took.usd, true)} · ${stopped.n} stopped ${usd(stopped.usd)} · ${between.n} in between${avg}${cost} on ${usd(at_risk)} at risk`;
}

function InstrumentsTable({ rows, staged }: { rows: IdeaRow[]; staged: number }) {
  const terms = termsLine(rows[staged]!);
  return (
    <>
      <table className="ta-table num" data-eid="agent.proposal.instruments">
        <thead>
          <tr>
            {["Instrument", "At risk", "Reward", "Pays", "Costs est.", "EV per $1"].map((head) => (
              <th key={head} scope="col">
                {head}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, at) => (
            <tr key={at} aria-current={at === staged ? "true" : undefined}>
              <td>{row.label}</td>
              {row.why !== null && row.at_risk === null ? (
                <td colSpan={5}>{row.why}</td>
              ) : (
                <>
                  <td>{dash(row.at_risk)}</td>
                  <td>{dash(row.reward)}</td>
                  <td>{row.pays}</td>
                  <td data-tip={row.why ?? undefined}>{dash(row.costs)}</td>
                  <td>{dash(row.ev_per_usd, signed)}</td>
                </>
              )}
            </tr>
          ))}
        </tbody>
      </table>
      {terms && (
        <p className="ta-terms num" data-eid="agent.proposal.terms">
          {terms}
        </p>
      )}
    </>
  );
}

function RoutesTable({ rows, brokerages }: { rows: Verdict[]; brokerages: Map<string, string> }) {
  const chosen = rows.find((row) => row.verdict === "chosen");
  return (
    <>
      <table className="ta-table num" data-eid="agent.proposal.routes">
        <thead>
          <tr>
            {["Brokerage", "Fees est.", "Exit slippage est.", "Limit fills", "All-in est."].map((head) => (
              <th key={head} scope="col">
                {head}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.account} aria-current={row === chosen ? "true" : undefined}>
              <td>
                {brokerages.has(row.account) && <AccountMark brokerage={brokerages.get(row.account)!} />}
                <span className="acct-nm">{row.alias}</span>
              </td>
              {row.cost ? (
                <>
                  <td>{dash(row.cost.fees)}</td>
                  <td>{row.cost.slippage ? `${row.cost.slippage.points} pts · ${usd(row.cost.slippage.usd)}` : "—"}</td>
                  <td>{dash(row.cost.fill_rate, percent)}</td>
                  <td>{dash(row.cost.all_in)}</td>
                </>
              ) : (
                <td colSpan={4}>{row.reason ?? "—"}</td>
              )}
            </tr>
          ))}
        </tbody>
      </table>
      {chosen?.cost && (
        <p className="ta-terms" data-eid="agent.proposal.routes.basis">
          {chosen.cost.basis}
        </p>
      )}
    </>
  );
}

/** The orders whose placed line was dismissed, hidden for the window's life. */
const forgotten = new Set<string>();

/** An order sent from an agent's draft: its intent's source is the draft's author, whoever pressed send. */
const agentDrafted = (row: Orders["rows"][number]): row is PlacedOrder =>
  "draft_rev" in row && row.draft_rev !== null && "source" in row.intent && typeof row.intent.source === "object" && "Agent" in row.intent.source;

/** The book account's agent draft, else the newest order sent from an agent's draft while it works, never an earlier one:
 *  `forget` hides that order's line and so every earlier one's. */
export function useProposed(): { proposed: Proposed | null; forget: () => void } {
  const account = useBookAccount()?.id ?? null;
  const face = faced(useNode<TicketRead>(account && `trading/${account}/ticket`).data);
  const proposal = face?.actor ? face : null;
  // Every order, not the working set: once the newest ends, no earlier one stands in.
  const orders = useNode<Orders>(account && `trading/${account}/orders`).data;
  const [, hid] = useState(0);
  if (!account) return { proposed: null, forget: () => {} };
  if (proposal) return { proposed: { account, face: proposal, placed: null }, forget: () => {} };
  // Rows come newest first, so a tie in the second keeps the first.
  const newest = (orders?.rows ?? []).filter(agentDrafted).reduce<PlacedOrder | null>((best, row) => (best && best.at_utc >= row.at_utc ? best : row), null);
  const placed = newest && newest.line_state !== null && !forgotten.has(newest.intent_id) ? newest : null;
  const forget = () => {
    if (placed) forgotten.add(placed.intent_id);
    hid((n) => n + 1);
  };
  return { proposed: placed ? { account, face: null, placed: orderOf(placed) } : null, forget };
}

/** Focuses the drawn ticket's first field, never its root: from the root, Enter places. An inactive stack tab's ticket is inert. */
const review = () =>
  [...document.querySelectorAll('[data-eid="tk"]')]
    .find((root) => !root.closest("[inert]"))
    ?.querySelector<HTMLInputElement>("input")
    ?.focus();

export function ProposalCard({ proposed, onForget }: { proposed: Proposed; onForget: () => void }) {
  const chain = useChainShown();
  const [clearing, setClearing] = useState(false);
  const [open, setOpen] = useState<"instruments" | "routes" | null>(null);
  const accounts = useNode<LinkNode>("link").data?.accounts;
  if (proposed.placed) {
    const { side, qty, symbol, type, limit, stop } = proposed.placed;
    const price = limit ?? stop;
    return (
      <section className="ta ta-proposal" data-eid="agent.proposal" data-dock="left" data-state="placed" aria-label="Agent's proposal">
        <p className="ta-placed" aria-live="polite">
          {`${sideQty(side, qty)} · ${symbol} ${type}`}
          {price !== null && ` · ${groupText(price)}`}
        </p>
        <IconAct className="ta-dismiss" label="Dismiss" eid="agent.proposal.forget" icon={X} onClick={onForget} />
      </section>
    );
  }
  const { face } = proposed;
  // `useProposed` hands over only a face with an actor.
  const actor = face.actor!;
  const { pane } = actor;
  const label = pane ? `${paneWho(pane)}'s pane's draft` : "Agent's proposal";
  const brokerages = new Map((accounts ?? []).map((row) => [row.id, row.brokerage]));
  const compare = actor.instruments;
  const staged = compare?.staged == null ? null : compare.rows[compare.staged];
  const route = face.route;
  const routed = route && "account" in route ? route : null;
  const rows = routed?.rows ?? [];
  const chosen = rows.find((row) => row.verdict === "chosen")?.cost ?? null;
  const toggle = (table: "instruments" | "routes") => setOpen(open === table ? null : table);
  const notNow = async () => {
    setClearing(true);
    const { status } = await draftPost(proposed.account, "draft/clear", {});
    setClearing(false);
    if (status >= 200 && status < 300) onForget();
  };
  return (
    <section className="ta ta-proposal" data-eid="agent.proposal" data-dock="left" data-state="proposed" aria-label={label}>
      <div className="ta-head">
        <span>{actor.chip}</span>
      </div>
      <p className="ta-headline">{face.header}</p>
      {face.legs && <p className="ta-legs num">{face.legs}</p>}
      <dl className="ta-figs num">
        {face.stats
          .filter((stat) => FIGS.includes(stat.label))
          .map((stat) => (
            <div key={stat.label} data-tip={stat.basis} data-eid="agent.proposal.fig">
              <dt>{stat.label}</dt>
              <dd>{stat.value}</dd>
            </div>
          ))}
      </dl>
      <div className="ta-picks num">
        {compare && staged && (
          <button type="button" data-eid="agent.proposal.instrument" data-tip={compare.basis} aria-expanded={open === "instruments"} onClick={() => toggle("instruments")}>
            <span>Instrument</span>
            <span>{staged.label}</span>
          </button>
        )}
        <button type="button" data-eid="agent.proposal.route" data-tip={routed ? routed.why : (route as { reason?: string } | undefined)?.reason} aria-expanded={open === "routes"} onClick={() => toggle("routes")} disabled={!routed}>
          <span>Route</span>
          <span>{routed ? routed.alias : "—"}</span>
        </button>
        {chosen && (
          <button type="button" data-eid="agent.proposal.allin" data-tip={chosen.basis} aria-expanded={open === "routes"} onClick={() => toggle("routes")}>
            <span>All-in est.</span>
            <span>{chosen.all_in === null ? "—" : `${usd(chosen.all_in)} est.`}</span>
          </button>
        )}
      </div>
      {open === "instruments" && compare && compare.staged !== null && <InstrumentsTable rows={compare.rows} staged={compare.staged} />}
      {open === "routes" && <RoutesTable rows={rows} brokerages={brokerages} />}
      {actor.rationale && <p className="ta-aside">{actor.rationale}</p>}
      <Origins origin={actor.origin} className="ta-origin" eid="agent.proposal.origin" />
      <p className="ta-verbatim">{actor.verbatim}</p>
      <div className="ta-acts">
        <button type="button" data-eid="agent.proposal.review" disabled={chain} onClick={review}>
          Review
        </button>
        <button type="button" data-eid="agent.proposal.dismiss" disabled={clearing} onClick={() => void notNow()}>
          Not now
        </button>
      </div>
    </section>
  );
}
