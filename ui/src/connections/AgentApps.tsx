// Connections' agent apps, the Your agent card's rows: of the platforms `GET /read/agent` lists, every app set up or pressed this visit, filled to three
// in `rankApps`' order; the rest named on one line, each a Connect in its More apps menu. Connect posts `agent/connect` for that one and says the
// kernel's answer on its row until the next press. Mounting posts `agent/detect` once, so an app installed since Taji started is listed. Nothing where
// this build has no `taji-register` (`platforms` null). With `only` (the Plugins sheet, which detects once itself) the rows are those apps', in that order, and nothing more.
import { useEffect, useRef, useState } from "react";
import { Menu } from "@base-ui/react/menu";
import type { components } from "@taji/wire";
import { invalidate, useNode, verb } from "@taji/plugin";
import { CircleAlert } from "lucide-react";
import { Button } from "@taji/kit/liquikit/button";
import { MenuPop } from "@taji/kit/ui/Pop";
import { refusal } from "../link/forms";
import { rankApps, type Platform } from "./apps";
import AppMark from "./AppMark";
import Row from "./Row";
import { agentAppsAsked } from "../shell/asked";

type Registration = components["schemas"]["AgentRegistration"];
/** A press's answer: `done`, connected; else the refusal's sentence. */
type Said = { done: true } | { error: string };

/** The rows drawn when fewer apps are set up or pressed: the hero's height at the sample desk's. */
const LEAD = 3;
/** The rest's names the More apps line spells out before "and K more". */
const NAMED = 3;

/** Lists an app installed since Taji started. */
export const detectAgents = () => void verb("agent/detect", {}).then(() => invalidate("agent"));

export default function AgentApps({ only }: { only?: string[] }) {
  const read = useNode<{ platforms: Platform[] | null }>("agent");
  const [said, setSaid] = useState<Record<string, Said>>({});
  const [busy, setBusy] = useState(false);
  // An app pressed this visit keeps its row, so its answer, a refusal's sentence above all, is read where every other is.
  const [pressed, setPressed] = useState<ReadonlySet<string>>(new Set());
  const alone = !only;
  useEffect(() => {
    if (alone) detectAgents();
  }, [alone]);
  const found = read.data?.platforms;
  // Asked from the desk's Connect an agent: the list scrolls into view once drawn, and stays there while what draws
  // above it later (the provider cards, the channels) grows, until the person scrolls or acts.
  const box = useRef<HTMLDivElement>(null);
  const [asked] = useState(() => alone && agentAppsAsked());
  const shown = read.error !== null || found != null;
  useEffect(() => {
    if (!shown || !asked) return;
    const list = box.current!;
    const grown = new ResizeObserver(() => list.scrollIntoView({ block: "center" }));
    for (const part of list.closest(".connections-main")?.children ?? [list]) grown.observe(part);
    const stop = () => grown.disconnect();
    const until = setTimeout(stop, 3000);
    const acts = ["wheel", "pointerdown", "keydown"] as const;
    for (const act of acts) addEventListener(act, stop, { once: true });
    return () => {
      stop();
      clearTimeout(until);
      for (const act of acts) removeEventListener(act, stop);
    };
  }, [shown, asked]);
  if (!shown) return null;
  const ranked = rankApps(found ?? []);
  const keeps = (row: Platform) => row.current || row.registered || pressed.has(row.id);
  const fill = ranked.filter((row) => !keeps(row)).slice(0, Math.max(0, LEAD - ranked.filter(keeps).length));
  const lead = only ? only.flatMap((id) => ranked.find((row) => row.id === id) ?? []) : ranked.filter((row) => keeps(row) || fill.includes(row));
  const rest = only ? [] : ranked.filter((row) => !lead.includes(row));
  const connect = async (row: Platform) => {
    setBusy(true);
    setPressed((was) => new Set(was).add(row.id));
    setSaid(({ [row.id]: _, ...rest }) => rest);
    const answer = await verb("agent/connect", { platforms: [row.id] });
    setBusy(false);
    const now = answer.status === 200 ? (answer.body as Registration).platforms?.find((one) => one.id === row.id) : undefined;
    const next: Said = now?.current ? { done: true } : { error: answer.status === 200 ? `${row.name} did not take Taji's entry` : refusal(answer.status, answer.body) };
    setSaid((was) => ({ ...was, [row.id]: next }));
    await invalidate("agent");
  };
  return (
    <>
      <div className="cx-rows" data-eid="agentapps.list" ref={box}>
        {ranked.length === 0 && <p className="cx-refused">{read.error ? `Taji could not read your agent apps: ${read.error.message}` : "Taji found no agent app on this device."}</p>}
        {lead.map((row) => {
          const one = said[row.id];
          const done = row.current || (one !== undefined && "done" in one);
          // The sub carries only what the trailing state (Connected, or Connect) does not say.
          const sub =
            one && "error" in one ? (
              <span className="mark failed">
                <CircleAlert size={16} strokeWidth={1.75} aria-hidden />
                {one.error}
              </span>
            ) : one ? (
              `Connected: start a new session in ${row.name}`
            ) : row.registered && !row.current ? (
              "Set up for another copy of Taji"
            ) : null;
          return (
            <Row
              key={row.id}
              eid={`agentapp.${row.id}`}
              logo={<AppMark app={row} />}
              name={row.name}
              sub={sub && <span data-eid={`agentapp.${row.id}.state`}>{sub}</span>}
              trailing={
                done ? (
                  <span className="linked">
                    <span className="dot" />
                    Connected
                  </span>
                ) : (
                  <Button variant="glass" size="small" data-eid={`agentapp.${row.id}.connect`} disabled={busy} aria-label={`Connect ${row.name}`} onClick={() => void connect(row)}>
                    Connect
                  </Button>
                )
              }
            />
          );
        })}
      </div>
      {rest.length > 0 && (
        <p className="cx-free" data-eid="agentapps.rest">
          <span className="cx-names">
            <span>
              {rest
                .slice(0, NAMED)
                .map((row) => row.name)
                .join(", ")}
            </span>
            {rest.length > NAMED && <span>{` and ${rest.length - NAMED} more`}</span>}
          </span>
          <Menu.Root>
            <Menu.Trigger
              render={
                <Button variant="glass" size="small" data-eid="agentapps.more">
                  More apps
                </Button>
              }
            />
            <MenuPop align="end" data-eid="agentapps.more.menu">
              {rest.map((row) => (
                <Menu.Item key={row.id} className="tb-item" data-eid={`agentapp.${row.id}.connect`} aria-label={`Connect ${row.name}`} disabled={busy} onClick={() => void connect(row)}>
                  <span className="app-item-mark">
                    <AppMark app={row} />
                  </span>
                  {row.name}
                </Menu.Item>
              ))}
            </MenuPop>
          </Menu.Root>
        </p>
      )}
    </>
  );
}
