// The link key leading a pane head's tools (`Pane.link`): the pane's syncing group's emoji, else an empty disc; its Chart
// syncing menu holds the five groups a pane joins to follow every chart in it, on any of the desk's layouts, and picking
// the joined one again leaves. Not a toolbar item: the key is its own Tab stop, ahead of the kind's tools.
import { Menu } from "@base-ui/react/menu";
import { CircleHelp } from "lucide-react";
import { LINKS, type Link } from "@taji/plugin";
import Float from "@taji/kit/ui/Float";
import { layoutAct, setLink } from "./layout";

export default function Linking({ deskId, paneId, link, idle, say }: { deskId: string; paneId: number; link: Link | null; idle: boolean; say: (line: Promise<string | null>) => void }) {
  const eid = `w.${paneId}.link`;
  const emoji = LINKS.find((one) => one.link === link)?.emoji;
  const word = idle ? `No ${emoji} chart on this layout: following the focused chart` : "Symbol/interval chart syncing";
  const pick = (next: Link) => say(layoutAct(deskId, setLink(deskId, paneId, next === link ? null : next)));
  return (
    <Menu.Root>
      <Menu.Trigger className="tb-btn ch-link" data-eid={eid} data-idle={idle || undefined} aria-label={word} data-tip={word} data-tip-side="bottom">
        {emoji ? <span className="ch-link-emoji">{emoji}</span> : <span className="ch-link-dot" />}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner className="presets-layer" side="bottom" align="start">
          <Menu.Popup className="ctxmenu lk-menu" render={(props) => <Float {...props} />} data-eid={`${eid}.menu`}>
            <div className="lk-head">
              Chart syncing
              <CircleHelp size={16} strokeWidth={1.75} aria-hidden />
            </div>
            <div className="lk-row">
              {LINKS.map((one) => (
                <Menu.Item key={one.link} className="lk-pick" aria-label={`Chart syncing with ${one.link} icon`} data-on={one.link === link || undefined} onClick={() => pick(one.link)}>
                  {one.emoji}
                </Menu.Item>
              ))}
            </div>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
