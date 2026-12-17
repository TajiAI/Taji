// The first run's Accounts step: each brokerage and data vendor whose manifest carries a `card`, in two panels, each row
// what it gives and needs and one Link to its sheet; every one is optional.
import { useState } from "react";
import { markOf } from "@taji/kit/book/AccountFace";
import { Button } from "@taji/kit/liquikit/button";
import Mark from "@taji/kit/shell/Mark";
import { useNode, type LinkNode } from "@taji/plugin";
import type { components } from "@taji/wire";
import TermsLink from "../connections/Terms";
import { formFor, providers, stagesOf, type CoverageNode, type PluginKind, type ProviderRow } from "../connections/model";
import type { AgentRow } from "../link/Ask";
import type { FormsNode } from "../link/forms";
import { openLink } from "../link/Sheet";

type Card = components["schemas"]["PluginCard"];
type Carded = PluginKind & { name?: string; card?: Card | null };

const BROKERAGES = ["alpaca", "ibkr", "schwab", "robinhood-agentic", "tradestation", "tradovate"];
const DATA = ["databento", "unusual-whales", "massive", "fred"];
/** The keyless sources named before "and N more". */
const NAMED = 4;

/** `rows` in `order`, then the rest by name. */
const ordered = (rows: ProviderRow[], order: string[], name: (row: ProviderRow) => string) => {
  const at = (row: ProviderRow) => (order.includes(row.key) ? order.indexOf(row.key) : order.length);
  return rows.toSorted((a, b) => at(a) - at(b) || name(a).localeCompare(name(b)));
};

export default function Accounts({ link, onContinue }: { link: LinkNode | undefined; onContinue: () => void }) {
  const node = useNode<CoverageNode>("data/coverage").data;
  const served = useNode<FormsNode>("link/forms").data?.forms;
  const plugins = useNode<Carded[]>("plugins").data;
  const agent = useNode<AgentRow[]>("agent/adapters").data?.filter((one) => one.installed).toSorted((a, b) => Number(b.last) - Number(a.last))[0];
  const rows = node && served && plugins ? providers(node, link, served, plugins) : null;
  // What was linked at the step's entry: a link made in it turns Skip for now into Continue.
  const [before, setBefore] = useState<Set<string> | null>(null);
  if (before === null && rows !== null) setBefore(new Set(rows.filter((row) => row.linked).map((row) => row.key)));
  const linkedHere = rows !== null && before !== null && rows.some((row) => row.linked && row.form !== null && !before.has(row.key));

  const cardOf = (key: string) => plugins?.find((one) => one.id === key)?.card ?? null;
  const nameOf = (row: ProviderRow) => plugins?.find((one) => one.id === row.key)?.name ?? row.label;
  const carded = (rows ?? []).filter((row) => cardOf(row.key) !== null);
  const keyless = (rows ?? []).filter((row) => row.form === null && row.linked && row.on).map(nameOf);
  const more = keyless.length - NAMED;

  const row = (one: ProviderRow) => {
    const card = cardOf(one.key)!;
    const stages = stagesOf(link, one.key, served!);
    const form = stages.length ? formFor(one.key, stages[0]!.env, served!) : one.form;
    const logo = markOf(one.key);
    const name = nameOf(one);
    const chips = [card.cost, card.needs, ...stages.map((stage) => (stage.env === "paper" ? "Paper" : "Live")), card.feed].filter((chip): chip is string => chip !== null);
    return (
      <li key={one.key} className="acc-row" data-eid={`first.account.${one.key}`}>
        <span className="acc-mark">{logo ? <img src={logo.src} style={{ height: logo.height }} alt="" /> : <Mark size={20} />}</span>
        <span className="acc-what">
          <span className="acc-line">
            <span className="acc-name">{name}</span>
            <span className="acc-value">{card.value}</span>
          </span>
          <span className="acc-chips">
            {chips.map((chip, i) => (
              <span key={i} className={chip === "Live" ? "acc-chip live" : "acc-chip"}>
                {chip}
              </span>
            ))}
          </span>
        </span>
        {one.linked ? (
          <span className="acc-linked" data-eid={`first.account.${one.key}.linked`}>
            Linked
          </span>
        ) : (
          form && (
            <Button variant="glass" size="small" data-eid={`first.account.${one.key}.link`} data-form={form} aria-label={`Link ${name}`} onClick={() => openLink(form)}>
              Link
            </Button>
          )
        )}
      </li>
    );
  };

  return (
    <div className="first-accounts" data-eid="first.accounts">
      <div className="acc-head">
        <h1 tabIndex={-1} data-eid="first.accounts.title">
          Link your accounts
        </h1>
        <p className="acc-lede" data-eid="first.accounts.lede">
          Each one is optional. {agent ? `${agent.name} can do the setup with you.` : "Taji walks you through it."}
        </p>
      </div>
      <div className="acc-panels">
        <section className="acc-panel" data-eid="first.brokerages">
          <h2 className="acc-ph">
            <b>Brokerages</b>
            <span>Trade from Taji. Their market data comes along.</span>
          </h2>
          <ul>{ordered(carded.filter((one) => one.kind === "venue"), BROKERAGES, nameOf).map(row)}</ul>
        </section>
        <section className="acc-panel" data-eid="first.data">
          <h2 className="acc-ph">
            <b>Market data</b>
            <span>Data only. No orders, no account access.</span>
          </h2>
          <ul>{ordered(carded.filter((one) => one.kind === "data"), DATA, nameOf).map(row)}</ul>
          {keyless.length > 0 && (
            <p className="acc-free" data-eid="first.keyless">
              Already on, no key: {keyless.slice(0, NAMED).join(", ")}
              {more > 0 && ` and ${more} more`}
            </p>
          )}
          <p className="acc-free" data-eid="first.sim">
            <Mark size={16} />
            Taji simulator: paper orders, no account
          </p>
        </section>
      </div>
      <div className="first-next">
        <span className="first-status">
          Link more any time in Connections · <TermsLink eid="first.terms" />
        </span>
        <Button variant="prominent" data-eid="first.continue" onClick={onContinue}>
          {linkedHere ? "Continue" : "Skip for now"}
        </Button>
      </div>
    </div>
  );
}
