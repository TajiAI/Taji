// Connections' agent apps, the Your agent card's rows: each platform `GET /read/agent` lists, set-up apps first (`rankApps`), with Connect, which posts `agent/connect` for that one and
// says the kernel's answer on its row until the next press. Mounting posts `agent/detect` once, so an app installed since Taji started is listed. Nothing where this build has no `taji-register` (`platforms` null).
import { useEffect, useRef, useState } from "react";
import type { components } from "@taji/wire";
import { invalidate, useNode, verb } from "@taji/plugin";
import { AppWindow, CircleAlert } from "lucide-react";
import { Button } from "@taji/kit/liquikit/button";
import { refusal } from "../link/forms";
import { appLogo, rankApps, type Platform } from "./apps";
import Row from "./Row";
import { agentAppsAsked } from "../shell/asked";

type Registration = components["schemas"]["AgentRegistration"];
/** A press's answer: `done`, connected; else the refusal's sentence. */
type Said = { done: true } | { error: string };

const caption = (row: Platform, said: Said | undefined) =>
  said && "done" in said ? `Connected: start a new session in ${row.name}` : row.registered ? "Set up for another copy of Taji" : "Not connected";

export default function AgentApps() {
  const read = useNode<{ platforms: Platform[] | null }>("agent");
  const [said, setSaid] = useState<Record<string, Said>>({});
  const [busy, setBusy] = useState(false);
  useEffect(() => void verb("agent/detect", {}).then(() => invalidate("agent")), []);
  const found = read.data?.platforms;
  // Asked from the desk's Connect an agent: the list scrolls into view once drawn, and stays there while what draws
  // above it later (the provider cards, the channels) grows, until the person scrolls or acts.
  const box = useRef<HTMLDivElement>(null);
  const [asked] = useState(agentAppsAsked);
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
  const platforms = found ?? [];
  const connect = async (row: Platform) => {
    setBusy(true);
    setSaid(({ [row.id]: _, ...rest }) => rest);
    const answer = await verb("agent/connect", { platforms: [row.id] });
    setBusy(false);
    const now = answer.status === 200 ? (answer.body as Registration).platforms?.find((one) => one.id === row.id) : undefined;
    const next: Said = now?.current ? { done: true } : { error: answer.status === 200 ? `${row.name} did not take Taji's entry` : refusal(answer.status, answer.body) };
    setSaid((was) => ({ ...was, [row.id]: next }));
    await invalidate("agent");
  };
  return (
    <div className="cx-rows" data-eid="agentapps.list" ref={box}>
      {platforms.length === 0 && <p className="cx-refused">{read.error ? `Taji could not read your agent apps: ${read.error.message}` : "Taji found no agent app on this device."}</p>}
      {rankApps(platforms).map((row) => {
        const one = said[row.id];
        const done = row.current || (one !== undefined && "done" in one);
        const logo = appLogo(row.id);
        return (
          <Row
            key={row.id}
            eid={`agentapp.${row.id}`}
            logo={logo ? <img src={logo} alt="" /> : <AppWindow size={20} strokeWidth={1.75} aria-hidden />}
            name={row.name}
            // A connected row's "Connected" is its trailing state's word: the sub carries only what that does not say.
            sub={
              row.current && one === undefined ? undefined : (
                <span data-eid={`agentapp.${row.id}.state`}>
                  {one && "error" in one ? (
                    <span className="mark failed">
                      <CircleAlert size={16} strokeWidth={1.75} aria-hidden />
                      {one.error}
                    </span>
                  ) : (
                    caption(row, one)
                  )}
                </span>
              )
            }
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
  );
}
