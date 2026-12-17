// Connections' Remote Control: the Vault card's second row, off `GET /read/remote`. Its first switch-on opens the link
// sheet (the form seated on `remote/link`); after it the switch serves (`remote/link`) and stops (`remote/stop`). ••• lists
// the paired phones, each with Forget and under it its open sessions, each with Sign out, then Pair a phone and Sign out of Tailscale.
import { createColumnHelper } from "@tanstack/react-table";
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { Ellipsis } from "lucide-react";
import { Fragment, useRef, useState } from "react";
import { invalidate, useDisplayTz, useNode, verb } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import IconAct from "@taji/kit/ui/IconAct";
import { MenuPop } from "@taji/kit/ui/Pop";
import Switch from "@taji/kit/ui/Switch";
import Table, { features } from "@taji/kit/table/Table";
import { refusal, type FormsNode, type LinkForm } from "../link/forms";
import type { FlowsNode } from "../link/flows";
import { openLink } from "../link/Sheet";
import { RowName, stamp } from "./Channels";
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

const paired = (n: number) => (n === 0 ? "No phone paired" : n === 1 ? "1 phone paired" : `${n} phones paired`);

/** The row's line under its name: on, the phone seen last; off, how many stay paired; linking with a phone, a
 *  relaunch turning back on. */
export function remoteLine(node: RemoteNode, zone: string): string {
  if (node.state === "unset") return "Use Taji from your phone";
  if (node.state === "linking") return node.devices.length > 0 ? "Turning on" : "Finish setting up";
  if (node.state === "off" || node.devices.length === 0) return paired(node.devices.length);
  const last = node.devices.reduce((a, b) => ((b.seen_utc ?? 0) > (a.seen_utc ?? 0) ? b : a));
  return last.seen_utc === null ? last.name : `${last.name} · ${stamp(last.seen_utc, zone)}`;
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

const col = createColumnHelper<typeof features, Shown>();
const columns = col.columns([
  col.display({
    id: "name",
    header: "",
    cell: (c) => {
      const { node, zone, said } = c.row.original;
      const warn = node.state === "reconnecting" ? "Reconnecting" : expiring(node, zone);
      return <RowName mark={null} name="Remote Control" eid="remote" caption={remoteLine(node, zone)} error={said ?? failed(node)} warn={warn} />;
    },
  }),
  col.display({
    id: "link",
    header: "",
    cell: (c) => <RemoteActs {...c.row.original} />,
  }),
]);

/** Remote Control's row; nothing while the build seats no remote form or `read/remote` has not answered. */
export default function Remote() {
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const form = forms?.find((one) => one.post?.route === "remote/link");
  const read = useNode<RemoteNode>(form ? "remote" : null);
  const zone = useDisplayTz();
  const [said, say] = useState<string | null>(null);
  if (!form || (!read.data && !read.error)) return null;
  return (
    <div data-eid="remote.list">
      <Table
        columns={columns}
        rows={read.data ? [{ node: read.data, form, zone, said, say }] : []}
        rowKey={() => "remote"}
        empty={read.error ? `Taji could not read Remote Control: ${read.error.message}` : ""}
        onRow={() => openLink(form.form)}
        rowProps={() => ({ "data-eid": "remote" })}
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
              ref={(el: HTMLElement | null) => void (row.current = el?.closest("tr") ?? null)}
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
      {on ? (
        <Switch eid="remote.link" label="Turn off Remote Control" on disabled={busy ? "" : undefined} onValueChange={(next) => next || void post("remote/stop", {})} />
      ) : (
        <Switch
          eid="remote.link"
          label="Turn on Remote Control"
          on={false}
          disabled={busy ? "" : undefined}
          onValueChange={(next) => next && (node.state === "off" ? void post("remote/link", {}) : openLink(form.form))}
        />
      )}
    </span>
  );
}
