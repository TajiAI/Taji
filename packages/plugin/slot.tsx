import type { ComponentType, ReactElement } from "react";
import Contained from "./contained";
import { fills, type Slots } from "./plugin";

/** Every fill of the slot, in order, each given the slot's props and contained if it throws; no wrapper element. */
export function Slot<K extends keyof Slots>({ name, ...props }: { name: K } & Slots[K]): ReactElement {
  return (
    <>
      {fills(name).map((fill, i) => {
        const Body = fill.Body as ComponentType<Slots[K]>;
        return (
          <Contained key={i}>
            <Body {...(props as unknown as Slots[K])} />
          </Contained>
        );
      })}
    </>
  );
}
