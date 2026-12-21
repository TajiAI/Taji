// The `taji.profile` pane (`stock_panes.rs` `ProfileProps`): the kit's `Profile` filling its pane.
import type { ComponentProps } from "react";
import type { PaneProps } from "@taji/plugin";
import { Profile } from "@taji/plugin/kit";
import "./profile.css";

type Part = ComponentProps<typeof Profile>;
export type ProfileProps = Omit<Part, "of"> & { source: Part["of"] };

/** `raw` as the props' object, or null where the pane holds none. */
export const propsOf = (raw: unknown): ProfileProps | null => (raw !== null && typeof raw === "object" && "source" in raw && "columns" in raw ? (raw as ProfileProps) : null);

export default function ProfilePane({ props: raw }: PaneProps) {
  const props = propsOf(raw);
  if (!props) {
    return (
      <p className="pf-empty" data-eid="stock.profile.empty">
        No profile yet: ask your agent for one
      </p>
    );
  }
  const { source, ...rest } = props;
  return (
    <div className="pf-pane">
      <Profile of={source} {...rest} />
    </div>
  );
}
