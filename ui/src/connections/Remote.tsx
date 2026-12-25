// Connections' Remote Control, the Your phone card's row, off `GET /read/remote`. Set up opens the link sheet (the form
// seated on `remote/link`); once set up, ••• lists the paired phones, each with Forget and under it its open sessions,
// each with Sign out, then Turn on (`remote/link`) or Turn off (`remote/stop`), Pair a phone and Sign out of Tailscale.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { CircleAlert, Ellipsis } from "lucide-react";
import { Fragment, useRef, useState } from "react";
import { invalidate, useDisplayTz, useNode, verb } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import IconAct from "@taji/kit/ui/IconAct";
import { MenuPop } from "@taji/kit/ui/Pop";
import { Button } from "@taji/kit/liquikit/button";
import { refusal, type FormsNode, type LinkForm } from "../link/forms";
import type { FlowsNode } from "../link/flows";
import { openLink } from "../link/Sheet";
import { stamp } from "./Channels";
import Row, { ProviderLogo } from "./Row";
import RowConfirm from "./Confirm";
import { HandRow } from "./RowState";

/** One sign-in's chain of device tokens, as `GET /read/remote` serves it (never a token): `ip` and `via` are its last request's,
 *  `current` the session of the token that asked, `agent` its sign-in's `User-Agent`. */
export type RemoteSession = {
  id: string;
  signed_in_utc: number;
  seen_utc: number;
  ip: string | null;
  via: "internet" | "tailnet" | null;
  app: boolean;
  agent: string | null;
  current: boolean;
};
/** A phone a passkey pairs; `synced` is the passkey's backup state: it also opens Taji from that account's other devices. */
export type RemoteDevice = { id: string; name: string; paired_utc: number; seen_utc: number | null; synced: boolean; sessions: RemoteSession[] };
/** `GET /read/remote`: `via` the arm's name, `error` the arm's last failure, a refusal word or a sentence, `open` the address its link asks
 *  the user to open; never a code. */
export type RemoteNode = {
  state: "unset" | "linking" | "off" | "on" | "reconnecting";
  via: string;
  error: string | null;
  host: string | null;
  owner: string | null;
  expires_utc: number | null;
  open: string | null;
  devices: RemoteDevice[];
};

/** How far ahead the row warns of the arm's sign-out. */
const WARN_S = 14 * 24 * 3600;

/** The row's line under its name: on, where the phone reaches it; a relaunch turning back on with a phone kept. */
export function remoteLine(node: RemoteNode): string {
  if (node.state === "unset") return "Not set up";
  if (node.state === "linking") return node.devices.length > 0 ? "Turning on" : "Finish setting up";
  if (node.state === "off") return "Off";
  return node.host ? `On · ${node.host}` : "On";
}

/** The sign-out the row warns of, within `WARN_S`. */
export const expiring = (node: RemoteNode, zone: string): string | null =>
  (node.state === "on" || node.state === "off") && node.expires_utc !== null && node.expires_utc - Date.now() / 1000 < WARN_S
    ? `Signs out ${stamp(node.expires_utc, zone)}`
    : null;

/** The row's alert for the arm's failure: its refusal word or sentence in the row's words; the setup sheet says why.
 *  While reconnecting, `error` is why, not a failure. */
const failed = (node: RemoteNode) =>
  node.error === null || node.state === "reconnecting" ? null : node.error === "signed_out" ? "Signed out" : "Stopped";

/** A phone's line in the menu: when it was last seen, and Synced. */
const deviceLine = (one: RemoteDevice, zone: string) => [one.seen_utc === null ? null : `Seen ${stamp(one.seen_utc, zone)}`, one.synced ? "Synced" : null].filter(Boolean).join(" · ");

const BROWSERS: [string, string][] = [["Edg/", "Edge"], ["CriOS", "Chrome"], ["Chrome/", "Chrome"], ["FxiOS", "Firefox"], ["Firefox/", "Firefox"], ["Safari/", "Safari"]];
const DEVICES: [string, string][] = [["iPhone", "iPhone"], ["iPad", "iPad"], ["Android", "Android"], ["Macintosh", "Mac"], ["Windows", "Windows"], ["Linux", "Linux"]];
const known = (table: [string, string][], agent: string | null) => table.find(([mark]) => agent?.includes(mark))?.[1] ?? null;

/** A sign-in's `User-Agent` as "<browser> on <device>". */
export const agentName = (agent: string | null): string => (agent === null ? "Browser" : `${known(BROWSERS, agent) ?? "Browser"} on ${known(DEVICES, agent) ?? "a device"}`);

/** A session's name: the Home Screen app, else its browser. */
export function sessionName(one: RemoteSession): string {
  if (!one.app) return agentName(one.agent);
  const device = known(DEVICES, one.agent);
  return device === null ? "Home Screen app" : `Home Screen app on ${device}`;
}

/** A session's line: whether it is the asker's, where from, since when and last seen. */
const sessionLine = (one: RemoteSession, zone: string) =>
  [one.current ? "This session" : null, one.ip, one.via, `since ${stamp(one.signed_in_utc, zone)}`, `seen ${stamp(one.seen_utc, zone)}`].filter(Boolean).join(" · ");

/** `said` is the last act's refusal, the row's line until the next act. */
type Shown = { node: RemoteNode; form: LinkForm; zone: string; said: string | null; say: (said: string | null) => void };

/** Remote Control's row, by `name`; nothing while the build seats no remote form or `read/remote` has not answered. */
export default function Remote({ name = "Remote Control" }: { name?: string }) {
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const form = forms?.find((one) => one.post?.route === "remote/link");
  const read = useNode<RemoteNode>(form ? "remote" : null);
  const zone = useDisplayTz();
  const [said, say] = useState<string | null>(null);
  if (!form || (!read.data && !read.error)) return null;
  if (!read.data) return <p className="cx-refused">Taji could not read Remote Control: {read.error!.message}</p>;
  const node = read.data;
  const warn = node.state === "reconnecting" ? "Reconnecting" : expiring(node, zone);
  const alert = said ?? failed(node) ?? warn;
  return (
    <div className="cx-rows" data-eid="remote.list">
      <Row
        eid="remote"
        logo={<ProviderLogo provider={form.plugin} />}
        name={name}
        sub={
          <span data-eid="remote.state">
            {alert ? (
              <span className={said ?? failed(node) ? "mark failed" : "mark"}>
                <CircleAlert size={16} strokeWidth={1.75} aria-hidden />
                {alert}
              </span>
            ) : (
              remoteLine(node)
            )}
          </span>
        }
        trailing={<RemoteActs node={node} form={form} zone={zone} said={said} say={say} />}
      />
    </div>
  );
}

/** What ••• asks before it acts: Sign out of Tailscale, Forget a phone, or Sign out a session. */
type Ask = { unlink: true } | { forget: RemoteDevice } | { sign_out: { session: string; name: string; current: boolean } };

function RemoteActs({ node, form, zone, said, say }: Shown) {
  const flow = useNode<FlowsNode>("flows").data?.[form.form];
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState<Ask | null>(null);
  // A refusal belongs to the confirm that raised it: opening or closing one clears it.
  const ask = (next: Ask | null) => {
    say(null);
    setAsking(next);
  };
  // The menu and its confirms drop below the whole row, so none covers its caption.
  const row = useRef<Element | null>(null);
  if (flow?.hand) return <HandRow flow={flow} />;
  const post = async (route: string, body: Record<string, unknown>) => {
    setBusy(true);
    say(null);
    const answer = await verb(route, body);
    setBusy(false);
    if (answer.status !== 200) return say(refusal(answer.status, answer.body));
    setAsking(null);
    if (route !== "flow/open") await invalidate("remote");
  };
  const on = node.state === "on" || node.state === "reconnecting";
  const set = on || node.state === "off";
  const forget = asking && "forget" in asking ? asking.forget : null;
  const signOut = asking && "sign_out" in asking ? asking.sign_out : null;
  // A click on an act is not a pick of the row.
  const keep = { onClick: (event: { stopPropagation: () => void }) => event.stopPropagation() };
  return (
    <span className="prov-sw rc-acts" {...keep}>
      {set && (
        <Popover.Root open={asking !== null} onOpenChange={(next) => next || ask(null)}>
          <Menu.Root onOpenChange={(open) => open && void invalidate("remote")}>
            <Menu.Trigger
              ref={(el: HTMLElement | null) => void (row.current = el?.closest(".cx-row") ?? null)}
              render={<IconAct label="Remote Control actions" eid="remote.more" icon={Ellipsis} tip="More" />}
            />
            <MenuPop anchor={row} align="end" data-eid="remote.actions">
              {node.state === "reconnecting" && node.error && (
                <span className="pick-cap rc-why" data-eid="remote.why">
                  {node.error}
                </span>
              )}
              {node.devices.map((one) => (
                <Fragment key={one.id}>
                  <Menu.Group className="rc-phone" aria-label={one.name} data-eid={`remote.device.${one.id}`}>
                    <span className="pick-text">
                      <span>{one.name}</span>
                      <span className="pick-cap">{deviceLine(one, zone)}</span>
                    </span>
                    <Menu.Item className="tb-item tb-item--down" aria-label={`Forget ${one.name}`} data-eid={`remote.device.${one.id}.forget`} onClick={() => ask({ forget: one })}>
                      Forget
                    </Menu.Item>
                  </Menu.Group>
                  {one.sessions.map((session) => {
                    const name = sessionName(session);
                    return (
                      <Menu.Group key={session.id} className="rc-phone rc-session" aria-label={name} data-eid={`remote.session.${session.id}`}>
                        <span className="pick-text">
                          <span>{name}</span>
                          <span className="pick-cap">{sessionLine(session, zone)}</span>
                        </span>
                        <Menu.Item
                          className="tb-item tb-item--down"
                          aria-label={`Sign out ${name}`}
                          data-eid={`remote.session.${session.id}.sign_out`}
                          onClick={() => ask({ sign_out: { session: session.id, name, current: session.current } })}
                        >
                          Sign out
                        </Menu.Item>
                      </Menu.Group>
                    );
                  })}
                </Fragment>
              ))}
              {node.devices.length > 0 && <Menu.Separator className="tb-sep" />}
              <Menu.Item
                className="tb-item"
                data-eid="remote.link"
                disabled={busy}
                onClick={() => void (on ? post("remote/stop", {}) : post("remote/link", {}))}
              >
                {on ? "Turn off Remote Control" : "Turn on Remote Control"}
              </Menu.Item>
              <Menu.Item className="tb-item" data-eid="remote.pair" onClick={() => openLink(form.form)}>
                Pair a phone
              </Menu.Item>
              {expiring(node, zone) !== null && (
                <Menu.Item
                  className="tb-item"
                  data-eid="remote.expiry"
                  onClick={() => {
                    const to = form.after_open?.to;
                    if (onPhone() && to?.startsWith("https://")) return void window.open(to, "_blank", "noopener");
                    void post("flow/open", { flow: form.form, step: "after" });
                  }}
                >
                  Turn off key expiry
                </Menu.Item>
              )}
              <Menu.Item className="tb-item tb-item--down" data-eid="remote.unlink" onClick={() => ask({ unlink: true })}>
                Sign out of Tailscale
              </Menu.Item>
            </MenuPop>
          </Menu.Root>
          {asking === null ? null : forget ? (
            <RowConfirm
              anchor={row}
              title={`Forget ${forget.name}?`}
              words={said ?? (forget.synced ? "Every device sharing its passkey signs out. Pair again to come back." : "It can no longer open Taji. Pair it again to come back.")}
              act="Forget"
              eid="remote.forget"
              busy={busy}
              onAct={() => void post("remote/forget", { device: forget.id })}
            />
          ) : signOut ? (
            <RowConfirm
              anchor={row}
              title={`Sign out ${signOut.name}?`}
              words={said ?? `${signOut.current ? "This page" : "It"} closes now. Unlock with your passkey to come back.`}
              act="Sign out"
              eid="remote.sign_out"
              busy={busy}
              onAct={() => void post("remote/sign_out", { session: signOut.session })}
            />
          ) : (
            <RowConfirm
              anchor={row}
              title="Sign out of Tailscale?"
              words={said ?? "Your phones cannot reach Taji until you sign in again."}
              act="Sign out"
              eid="remote.unlink"
              busy={busy}
              onAct={() => void post("remote/unlink", {})}
            />
          )}
        </Popover.Root>
      )}
      {!set && (
        <Button variant="glass" size="small" data-eid="remote.setup" onClick={() => openLink(form.form)}>
          Set up
        </Button>
      )}
    </span>
  );
}
