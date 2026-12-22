// The first run's Agents step: the agent apps `GET /read/agent` lists, the likeliest four ticked, connected in one
// `agent/connect` press; beside them, a sample of what an agent does on the desk. First lists the step only where
// `platforms` is not null (`stepsFor`).
import { useEffect, useState } from "react";
import { ChevronDown, LayoutGrid } from "lucide-react";
import { invalidate, type LinkNode, useNode, verb } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import { devicePlace } from "../link/device";
import { refusal } from "../link/forms";
import { rankApps, type Platform } from "../connections/apps";
import AppMark from "../connections/AppMark";
import Preview from "./Preview";
import "./agents.css";

/** The press on `ids`: `posting` those in flight (after Try again, the ones that failed), then answered, with the kernel's reason for a 502. */
type Press = { ids: string[]; posting: string[]; done: false } | { ids: string[]; done: true; reason: string | null };

/** The rows shown before "N more". */
const FEW = 4;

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

  const connect = async (ids: string[], posting = ids) => {
    setAbove(null);
    setPress({ ids, posting, done: false });
    const answer = await verb("agent/connect", { platforms: posting });
    await invalidate("agent");
    if (answer.status === 200 || answer.status === 502) setPress({ ids, done: true, reason: answer.status === 502 ? refusal(answer.status, answer.body) : null });
    else {
      setPress(null);
      setAbove(refusal(answer.status, answer.body));
    }
  };

  const posted = press ? ranked.filter((row) => press.ids.includes(row.id)) : [];
  const failed = press?.done ? posted.filter((row) => !row.current && !row.registered) : [];
  const shown = all ? ranked : ranked.slice(0, FEW);
  const rest = ranked.length - shown.length;
  // "N more" leaves as it is pressed: its focus goes to the first app it reveals.
  const revealed = ranked.find((row, at) => at >= FEW && !row.current)?.id;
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
                  <span className="fa-mark" aria-hidden="true">
                    <AppMark app={row} />
                  </span>
                  <span className="fa-words">
                    <span className="fa-name">{row.name}</span>
                    {!press.done && press.posting.includes(row.id) ? (
                      <span className="fa-state">
                        <i className="spin" aria-hidden="true" />
                        Adding Taji
                      </span>
                    ) : on ? (
                      <span className="fa-state ok">Connected</span>
                    ) : (
                      <span className="fa-state no">{(press.done && press.reason) || `${row.name} did not take Taji's entry`}</span>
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
          <ul className="fa-list" aria-label="Agent apps to connect" data-eid="first.agents.list">
            {read.error && <li className="fa-note">Taji could not read your agent apps: {read.error.message}</li>}
            {read.data && ranked.length === 0 && <li className="fa-note">Taji found no agent app on {place}.</li>}
            {shown.map((row) => (
              <li key={row.id}>
                <label className="fa-row" data-eid={`first.agent.${row.id}`}>
                  <span className="fa-mark" aria-hidden="true">
                    <AppMark app={row} />
                  </span>
                  <span className="fa-words">
                    <span className="fa-name">{row.name}</span>
                    <span className="fa-cap">{row.current ? "Connected" : `Found on ${place}`}</span>
                  </span>
                  <input type="checkbox" aria-label={row.name} checked={row.current || picked.has(row.id)} disabled={row.current} autoFocus={row.id === revealed} onChange={() => toggle(row.id)} />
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
            <Button variant="prominent" size="large" block data-eid="first.agents.go" disabled={press !== null || named.length === 0} onClick={() => void connect(named.map((row) => row.id))}>
              {press && <i className="spin" aria-hidden="true" />}
              {named.length === 0 ? "Pick at least one app" : only ? `Connect ${only.name}` : `Connect ${named.length} apps`}
            </Button>
          )}
          {press && failed.length > 0 && (
            <button type="button" className="text-btn fa-skip" data-eid="first.agents.again" onClick={() => void connect(press.ids, failed.map((row) => row.id))}>
              Try again
            </button>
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
