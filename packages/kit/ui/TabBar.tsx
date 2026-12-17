// Plain underline tab list on Base UI Tabs.List + Tabs.Tab.
import { Tabs } from "@base-ui/react/tabs";
import type { ReactNode } from "react";
import { useTabBar } from "./Segmented";
import "./segmented.css";

export type TabItem = { value: string; name: ReactNode; eid: string };

/** Renders inside a `Tabs.Root` whose value is `value`; the bar sits under that tab. */
export default function TabBar({
  tabs,
  value,
  label,
  eid,
}: {
  tabs: readonly TabItem[];
  value: string;
  label: string;
  eid: string;
}) {
  const { group, itemRef, bar } = useTabBar(value);
  return (
    <Tabs.List ref={group} className="seg tabs" data-eid={eid} aria-label={label} activateOnFocus>
      {tabs.map((tab) => (
        <Tabs.Tab
          key={tab.value}
          ref={itemRef(tab.value)}
          className="seg-btn"
          value={tab.value}
          data-tab={tab.value}
          data-eid={tab.eid}
        >
          {tab.name}
        </Tabs.Tab>
      ))}
      {bar && <span className="seg-bar" aria-hidden="true" style={{ width: bar.w, transform: `translateX(${bar.x}px)` }} />}
    </Tabs.List>
  );
}
