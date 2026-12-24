// One version menu for every tool the agent writes: a written plugin (`plugins/<id>`), a Desk custom (`desk/<d>/indicators/<name>`) and a
// saved playbook (`desk/<d>/playbooks/<p>`) each list at `<base>/versions` and seat at `<base>/seat {version}`; the next write runs.
import { Menu } from "@base-ui/react/menu";
import { Check } from "lucide-react";
import { useState, type ReactNode } from "react";
import { ago } from "@taji/kit/news/rows";
import { refusalLine } from "@taji/kit/trade/refusal";
import { MenuPop } from "@taji/kit/ui/Pop";
import { Updown } from "@taji/kit/ui/Select";
import { useNode } from "../state/store";
import { verb } from "../state/wire";

/** What `PluginVersions` and `DeskVersions` share: the version that runs and each version, oldest first; `runs` absent runs (a written plugin's). */
type Listed = { seated: number | null; versions: { version: number; note: string; at_utc: number; from?: string | null; runs?: boolean; expected_changed?: string[] }[] };

/** `version` seated at `base`; the refusal's line, else null. */
export const seatAt = async (base: string, version: number): Promise<string | null> => {
  const answer = await verb(`${base}/seat`, { version });
  return answer.status === 200 ? null : refusalLine(answer.status, answer.body);
};

/** `version` seated at `base`, and its line: what runs now, else the refusal. */
export const seatSaid = async (base: string, version: number): Promise<{ line: string; seated: boolean }> => {
  const refused = await seatAt(base, version);
  return refused === null ? { line: `Now runs @${version}.`, seated: true } : { line: refused, seated: false };
};

/** The newest version below the seated one that runs (`runs` absent runs); null with none seated or none below. */
export function runsBefore(listed: Pick<Listed, "seated" | "versions">): number | null {
  const seated = listed.seated;
  const below = seated === null ? [] : listed.versions.filter((one) => one.version < seated && one.runs !== false).map((one) => one.version);
  return below.length ? Math.max(...below) : null;
}

/** The trigger (`children`, then the chevron) opens `base`'s versions, newest first, read once opened: `@N`, its note (and the version it was
 *  forked from), a line for each expected answer it changed, its time, the seated one checked; one that did not compile is disabled. A pick seats it, then says what runs (`seated`),
 *  else the refusal. `keys` (`tipKeys`) name the trigger's key. */
export function Versions({
  base,
  tip,
  className,
  eid,
  onSaid,
  keys,
  children,
}: {
  base: string;
  tip: string;
  className: string;
  eid: string;
  onSaid?: (line: string, seated: boolean) => void;
  keys?: { "data-tip-keys"?: string; "aria-keyshortcuts"?: string };
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const { data: versions, error } = useNode<Listed>(open ? `${base}/versions` : null);
  const now = Date.now();
  return (
    <Menu.Root open={open} onOpenChange={setOpen}>
      <Menu.Trigger className={className} data-eid={eid} data-tip={tip} {...keys}>
        {children}
        <Updown />
      </Menu.Trigger>
      <MenuPop align="start" className="pv-menu" data-eid="versions">
        {versions ? (
          <Menu.RadioGroup value={String(versions.seated)} onValueChange={(next: string) => void seatSaid(base, Number(next)).then(({ line, seated }) => onSaid?.(line, seated))}>
            {[...versions.versions].reverse().map((one) => (
              <Menu.RadioItem key={one.version} className="tb-item tb-item--check pv" value={String(one.version)} disabled={one.runs === false} closeOnClick data-eid="version">
                <Menu.RadioItemIndicator className="tb-check" keepMounted>
                  <Check size={16} strokeWidth={1.75} aria-hidden="true" />
                </Menu.RadioItemIndicator>
                <span className="pv-n num">@{one.version}</span>
                <span className="pv-said">
                  <span className="pv-note">
                    {one.from ? `${one.note}, from ${one.from}` : one.note}
                    {one.runs === false && <span className="pv-why"> · did not compile</span>}
                  </span>
                  {one.expected_changed?.map((line) => (
                    <span key={line} className="pv-moved">
                      {line}
                    </span>
                  ))}
                </span>
                <span className="pv-at num">{ago(one.at_utc * 1000, now)}</span>
              </Menu.RadioItem>
            ))}
          </Menu.RadioGroup>
        ) : error ? (
          <p className="pending-line" role="status">
            Could not read the versions: {error.message}
          </p>
        ) : (
          <p className="pending-line" role="status">
            Reading versions
          </p>
        )}
      </MenuPop>
    </Menu.Root>
  );
}
