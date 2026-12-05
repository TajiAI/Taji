// The open vault's rows, the lock clock, and the backup password's shown-once
// line, shared by the welcome, the link sheet and the shell.
import { Check, Copy } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { type LinkNode, invalidate, useDisplayTz, verb } from "@taji/plugin";
import { Input } from "@taji/kit/liquikit/field";
import Switch from "@taji/kit/ui/Switch";
import Said, { type SaidValue, useSaid } from "@taji/kit/ui/Said";
import { deviceName, deviceNote } from "./device";
import { FieldRow } from "./FieldRow";
import { refusal } from "./forms";
import "./vault.css";
import { enter } from "@taji/kit/shell/keys";
import Act from "@taji/kit/ui/Act";

/** An act the backup password typed now proves: `wrong` that password refused, the field's words; `said` any other refusal. */
export type Proven = "ok" | "cancelled" | { wrong: string } | { said: string };

/** The sheet's device and backup-password acts (`ui/src/sheet/vault.ts`), or the page's `door` to the sheet, whose
 *  token alone may make them (`wire/routes.rs`). */
type Acts =
  | { door: () => void }
  | {
      enroll: (current: string) => Promise<Proven>;
      prove: (current: string) => Promise<Proven>;
      rekey: (current: string, password: string) => Promise<Proven>;
      generate: () => string;
    };

/** The open vault's rows: the 12-hour lock, the device turned on (again) where one can, a new backup password shown before
 *  the vault is re-sealed under it. The device's and the backup password's acts each take the current backup password
 *  first, in a field under the row. */
export function VaultRows({ link, acts }: { link: LinkNode | undefined; acts: Acts }) {
  const device = deviceName(link);
  const unbound = deviceNote(link);
  const [busy, setBusy] = useState(false);
  const [saidRow, setSaidRow] = useState<"ttl" | "device" | "backup" | null>(null);
  const [said, say] = useSaid();
  // The new backup password shown, the current one it replaces (null: refused as wrong, asked again under it), and the
  // rekey's refusal: nothing is posted until "I saved it".
  const [shown, setShown] = useState<{ password: string; current: string | null } | null>(null);
  const [shownSaid, sayShown] = useSaid();
  // The row whose act waits on the current backup password, what is typed, and its refusal.
  const [asking, setAsking] = useState<"device" | "backup" | null>(null);
  const [current, setCurrent] = useState("");
  const [refused, sayRefused] = useSaid();
  const post = async (hours: number | null) => {
    if (busy) return;
    setBusy(true);
    say(null);
    const answer = await verb("link/vault/ttl", { hours });
    setBusy(false);
    if (answer.status !== 200) {
      setSaidRow("ttl");
      say(refusal(answer.status, answer.body));
    }
    await invalidate("link");
  };
  // The first press asks for the current password; the next, or Enter, turns the device on, or proves the password and
  // only then shows the new one.
  const act = async (row: "device" | "backup") => {
    if ("door" in acts) return acts.door();
    if (busy || shown) return;
    say(null);
    if (asking !== row) {
      setAsking(row);
      setCurrent("");
      return sayRefused(null);
    }
    if (current === "") return sayRefused("Type your backup password");
    const typed = current;
    setCurrent("");
    sayRefused(null);
    setBusy(true);
    const got = await (row === "backup" ? acts.prove(typed) : acts.enroll(typed));
    setBusy(false);
    if (typeof got === "object" && "wrong" in got) return sayRefused(got.wrong);
    setAsking(null);
    if (typeof got === "object") {
      setSaidRow(row);
      return say(got.said);
    }
    if (got === "ok" && row === "backup") {
      sayShown(null);
      return setShown({ password: acts.generate(), current: typed });
    }
    if (got === "ok") {
      setSaidRow(row);
      say("Turned on");
    }
    await invalidate("link");
  };
  // "I saved it": the rekey under the password shown, which stays until a 200. A wrong current password is asked again under it.
  const confirm = async () => {
    if (busy || !shown || "door" in acts) return;
    const typed = shown.current ?? current;
    if (typed === "") return sayRefused("Type your backup password");
    setCurrent("");
    sayRefused(null);
    setBusy(true);
    const got = await acts.rekey(typed, shown.password);
    setBusy(false);
    if (got === "ok") {
      sayShown(null);
      setShown(null);
      return invalidate("link");
    }
    if (typeof got === "object" && "wrong" in got) {
      sayShown(null);
      setShown({ ...shown, current: null });
      return sayRefused(got.wrong);
    }
    setShown({ ...shown, current: typed });
    sayShown(got === "cancelled" ? "Cancelled" : got.said);
  };
  const field = (go: () => void) => (
    <FieldRow label="Backup password" error={<Said className="ls-err" data-eid="link.sheet.current.error" said={refused} />} invalid={refused !== null}>
      <Input
        className="key"
        type="password"
        name="password"
        required
        autoComplete="current-password"
        spellCheck={false}
        autoFocus
        disabled={busy}
        value={current}
        onChange={(event) => setCurrent(event.target.value)}
        onKeyDown={(event) => {
          if (!enter(event)) return;
          event.preventDefault();
          go();
        }}
        data-eid="link.sheet.current"
      />
    </FieldRow>
  );
  const ask = (row: "device" | "backup") => asking === row && field(() => void act(row));
  if (shown) {
    return (
      <>
        <Saved password={shown.password} eid="link.sheet.rekey.shown" busy={busy} said={shownSaid} onSaved={() => void confirm()} />
        {shown.current === null && field(() => void confirm())}
      </>
    );
  }
  const line = (row: "ttl" | "device" | "backup") => (
    <Said className="vr-said" data-eid={`link.sheet.${row}.said`} said={saidRow === row ? said : null} />
  );
  return (
    <div className="vault-rows" data-eid="link.sheet.vault-rows">
      <div className="vr">
        <span className="ls-label">Lock after 12 hours</span>
        {line("ttl")}
        <Switch on={link?.vault?.ttl_hours !== null} label="Lock after 12 hours" eid="link.sheet.ttl" onValueChange={(on) => void post(on ? 12 : null)} />
      </div>
      {device && (
        <div className="vr">
          <span className="ls-label">{device}</span>
          {line("device")}
          <Act className="vr-act" eid="link.sheet.device" disabled={busy} onClick={() => void act("device")}>
            {link?.vault?.device?.enrolled ? "Turn on again" : "Turn on"}
          </Act>
        </div>
      )}
      {unbound && <p className="ls-note">{unbound}</p>}
      {ask("device")}
      <div className="vr">
        <span className="ls-label">Backup password</span>
        {line("backup")}
        <Act className="vr-act" eid="link.sheet.rekey" disabled={busy} onClick={() => void act("backup")}>
          New backup password
        </Act>
      </div>
      {ask("backup")}
    </div>
  );
}

export const ONCE = "Your backup password always opens the vault. Save it in your password manager: Taji shows it once.";

export const COPY_FAILED = "Could not copy. Select the password and copy it.";

/** A generated backup password, shown before anything is sealed under it: Copy, then "I saved it", which seals. `line` false
 *  when the host shows `ONCE` itself; `said` the seal's refusal, the password still shown and "I saved it" again; `children`
 *  the host's other acts beside it. */
export function Saved({
  password,
  eid,
  onSaved,
  line = true,
  busy = false,
  said = null,
  children,
}: {
  password: string;
  eid: string;
  onSaved: () => void;
  line?: boolean;
  busy?: boolean;
  said?: SaidValue | null;
  children?: ReactNode;
}) {
  const [copied, setCopied] = useState(false);
  const [copyErr, sayCopyErr] = useSaid();
  const copy = () =>
    navigator.clipboard.writeText(password).then(
      () => {
        setCopied(true);
        sayCopyErr(null);
      },
      () => {
        setCopied(false);
        sayCopyErr(COPY_FAILED);
      },
    );
  return (
    <div className="vault-saved" data-eid={eid}>
      {line && <p className="vs-line">{ONCE}</p>}
      <div className="vs-acts">
        <code className="vs-pw" data-eid={`${eid}.password`}>
          {password}
        </code>
        <button type="button" className="vs-copy" data-eid={`${eid}.copy`} onClick={() => void copy()}>
          {copied ? <Check size={16} strokeWidth={1.75} /> : <Copy size={16} strokeWidth={1.75} />}
          {copied ? "Copied" : "Copy"}
        </button>
        <Act variant="safe" className="vs-go" eid={`${eid}.saved`} disabled={busy} onClick={onSaved}>
          I saved it
        </Act>
        {children}
      </div>
      <Said as="p" className="vs-said" data-eid={`${eid}.said`} said={said ?? copyErr} />
    </div>
  );
}

/** The seal's way on without the device: the password slot alone, the device turned on later. */
export const BY_PASSWORD = "Use a backup password only";

const SOON = 10 * 60;

/** `locks_at` as `HH:MM` in the display zone while it is within 10 minutes, else null. */
export function useLocksSoon(link: LinkNode | undefined): string | null {
  const zone = useDisplayTz();
  const at = link?.vault?.locks_at;
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const beat = setInterval(() => setNow(Date.now() / 1000), 15_000);
    return () => clearInterval(beat);
  }, []);
  if (typeof at !== "number" || at <= now || at - now > SOON) return null;
  return new Date(at * 1000).toLocaleTimeString("en-US", { timeZone: zone, hour12: false, hour: "2-digit", minute: "2-digit" });
}
