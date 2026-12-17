// The first run's Agents step: the agent apps `GET /read/agent` lists, the likeliest four ticked, connected in one
// `agent/connect` press; beside them, a sample of what an agent does on the desk. First lists the step only where
// `platforms` is not null (`stepsFor`).
import { useEffect, useState } from "react";
import { useReducedMotion } from "motion/react";
import { AppWindow, ChevronDown, LayoutGrid } from "lucide-react";
import { invalidate, type LinkNode, useNode, verb } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import { devicePlace } from "../link/device";
import { refusal } from "../link/forms";
import { appLogo, rankApps, type Platform } from "../connections/apps";
import "./agents.css";

/** The press: in flight on `ids`, then answered, with the kernel's reason for a 502. */
type Press = { ids: string[]; done: false } | { ids: string[]; done: true; reason: string | null };

/** The rows shown before "N more". */
const FEW = 4;
const SAMPLE = "Add the 50-day average. Alert me at 760.";

export default function Agents({ link, onNext }: { link: LinkNode | undefined; onNext: () => void }) {
  const read = useNode<{ platforms: Platform[] | null }>("agent");
  const [ticked, setTicked] = useState<Set<string> | null>(null);
  const [all, setAll] = useState(false);
  const [press, setPress] = useState<Press | null>(null);
  const [above, setAbove] = useState<string | null>(null);
  useEffect(() => void verb("agent/detect", {}).then(() => invalidate("agent")), []);
  const ranked = rankApps(read.data?.platforms ?? []);
  const picked = ticked ?? new Set(ranked.slice(0, FEW).flatMap((row) => (row.current ? [] : [row.id])));
  const named = ranked.filter((row) => picked.has(row.id));
  const toggle = (id: string) => setTicked(new Set(picked.has(id) ? [...picked].filter((one) => one !== id) : [...picked, id]));

  const connect = async () => {
    const ids = named.map((row) => row.id);
    setAbove(null);
    setPress({ ids, done: false });
    const answer = await verb("agent/connect", { platforms: ids });
    await invalidate("agent");
    if (answer.status === 200 || answer.status === 502) setPress({ ids, done: true, reason: answer.status === 502 ? refusal(answer.status, answer.body) : null });
    else {
      setPress(null);
      setAbove(refusal(answer.status, answer.body));
    }
  };

  const posted = press ? ranked.filter((row) => press.ids.includes(row.id)) : [];
  const shown = all ? ranked : ranked.slice(0, FEW);
  const rest = ranked.length - shown.length;
  const anyOn = ranked.some((row) => row.current);
  const place = devicePlace(link);
  const lead = ranked.find((row) => row.current || picked.has(row.id));
  const only = named.length === 1 ? named[0]! : null;

  return (
    <div className="first-agents" data-eid="first.agents">
      <div className="fa-pick">
        <h1 data-eid="first.agents.title">Bring your agents</h1>
        <p className="fa-lead">The agent apps you already use work this desk with you. Live orders wait for your yes.</p>
        {above && (
          <p className="fa-said" role="alert" data-eid="first.agents.said">
            {above}
          </p>
        )}
        {press ? (
          <ul className="fa-list" data-eid="first.agents.list">
            {posted.map((row) => {
              const on = row.current || row.registered;
              return (
                <li key={row.id} className="fa-row" data-eid={`first.agent.${row.id}`}>
                  <AppMark id={row.id} />
                  <span className="fa-words">
                    <span className="fa-name">{row.name}</span>
                    {!press.done ? (
                      <span className="fa-state">
                        <i className="spin" aria-hidden="true" />
                        Adding Taji
                      </span>
                    ) : on ? (
                      <span className="fa-state ok">Connected</span>
                    ) : (
                      <span className="fa-state no">{press.reason ?? `${row.name} did not take Taji's entry`}</span>
                    )}
                  </span>
                </li>
              );
            })}
            {press.done && posted.some((row) => row.current || row.registered) && (
              <li className="fa-note" data-eid="first.agents.note">
                An app already open picks up Taji in a new chat.
              </li>
            )}
          </ul>
        ) : (
          <ul className="fa-list" role="group" aria-label="Agent apps to connect" data-eid="first.agents.list">
            {read.error && <li className="fa-note">Taji could not read your agent apps: {read.error.message}</li>}
            {read.data && ranked.length === 0 && <li className="fa-note">Taji found no agent app on {place}.</li>}
            {shown.map((row) => (
              <li key={row.id}>
                <label className="fa-row" data-eid={`first.agent.${row.id}`}>
                  <AppMark id={row.id} />
                  <span className="fa-words">
                    <span className="fa-name">{row.name}</span>
                    <span className="fa-cap">{row.current ? "Connected" : `Found on ${place}`}</span>
                  </span>
                  <input type="checkbox" aria-label={row.name} checked={row.current || picked.has(row.id)} disabled={row.current} onChange={() => toggle(row.id)} />
                </label>
              </li>
            ))}
            {rest > 0 && (
              <li>
                <button type="button" className="fa-row fa-more" data-eid="first.agents.more" onClick={() => setAll(true)}>
                  <span className="fa-mark" aria-hidden="true">
                    <LayoutGrid />
                  </span>
                  <span className="fa-words">{rest} more</span>
                  <ChevronDown className="fa-chev" aria-hidden="true" />
                </button>
              </li>
            )}
          </ul>
        )}
        <div className="fa-acts">
          {press?.done || (named.length === 0 && anyOn) ? (
            <Button variant="prominent" size="large" block data-eid="first.agents.go" onClick={onNext}>
              Continue
            </Button>
          ) : (
            <Button variant="prominent" size="large" block data-eid="first.agents.go" disabled={press !== null || named.length === 0} onClick={() => void connect()}>
              {press && <i className="spin" aria-hidden="true" />}
              {named.length === 0 ? "Pick at least one app" : only ? `Connect ${only.name}` : `Connect ${named.length} apps`}
            </Button>
          )}
          {!press && (
            <button type="button" className="text-btn fa-skip" data-eid="first.agents.skip" onClick={onNext}>
              Not now
            </button>
          )}
        </div>
      </div>
      <Preview name={lead?.name ?? null} />
    </div>
  );
}

/** An app's mark in its tile, Taji's generic app where it has none. */
function AppMark({ id }: { id: string }) {
  const logo = appLogo(id);
  return <span className="fa-mark" aria-hidden="true">{logo ? <img src={logo} alt="" /> : <AppWindow />}</span>;
}

/** A small desk with a sample ask typed into its centred composer. */
function Preview({ name }: { name: string | null }) {
  const still = useReducedMotion() ?? false;
  const [typed, setTyped] = useState(still ? SAMPLE.length : 0);
  useEffect(() => {
    if (still || typed >= SAMPLE.length) return;
    const next = setTimeout(() => setTyped(typed + 1), typed === 0 ? 600 : 40);
    return () => clearTimeout(next);
  }, [still, typed]);
  return (
    <figure className="fa-preview" data-eid="first.agents.preview">
      <figcaption>
        <span>{name ? `What ${name} does on your desk` : "What your agent does on your desk"}</span>
        <span className="fa-chip">Sample</span>
      </figcaption>
      <div className="fa-mini" aria-hidden="true">
        <div className="fa-chart">
          <span className="fa-sym">SPY · 1D</span>
          <svg viewBox="0 0 400 200" preserveAspectRatio="none">
            <path className="up" d={CANDLES.up} />
            <path className="down" d={CANDLES.down} />
          </svg>
        </div>
        <div className="fa-composer" data-eid="first.agents.sample">
          {SAMPLE.slice(0, typed)}
          {typed < SAMPLE.length && <i className="fa-caret" />}
        </div>
      </div>
    </figure>
  );
}

/** Fixed sample candles, rising then falling back, as two paths: up and down bodies with their wicks. */
const CANDLES = (() => {
  let seed = 11;
  const rand = () => (seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296;
  const n = 48;
  const step = 400 / n;
  const y = (price: number) => 200 - ((price - 680) / 115) * 200;
  const out = { up: "", down: "" };
  let close = 735;
  for (let i = 0; i < n; i++) {
    const open = close;
    const goal = 735 + 45 * Math.sin((i / (n - 1)) * Math.PI) - 30 * (i / n);
    close = open + (goal - open) * 0.3 + (rand() - 0.5) * 11;
    const high = Math.max(open, close) + rand() * 5;
    const low = Math.min(open, close) - rand() * 5;
    const x = i * step + step / 2;
    const top = y(Math.max(open, close));
    const body = Math.max(1.5, Math.abs(y(open) - y(close)));
    out[close >= open ? "up" : "down"] += `M${x.toFixed(1)} ${y(high).toFixed(1)}V${y(low).toFixed(1)}M${(x - step * 0.3).toFixed(1)} ${top.toFixed(1)}h${(step * 0.6).toFixed(1)}v${body.toFixed(1)}h${(-step * 0.6).toFixed(1)}Z`;
  }
  return out;
})();
