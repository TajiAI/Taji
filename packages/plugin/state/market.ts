// The page's one `/ws/market`, opened by its first user: every frame goes to
// every user, each of which reads only the ids it sent, and every open (the
// first and each reconnect) asks each user to stream again.
import { openSocket, type MarketEvent } from "./socket";

/** `down` hears every close; `terminal` where the socket will not be reopened (the kernel refused its token). */
export type MarketUser = { frame(header: MarketEvent, arrow: Uint8Array | null): void; opened(): void; down?(terminal: boolean): void };

const users = new Set<MarketUser>();
let socket: ReturnType<typeof openSocket> | null = null;
let closed = false;

/** The socket was closed for good: a user that joins after it never hears `down`, so it asks here. */
export const closedForGood = () => closed;

/** `user` hears the socket from now on; the send drops a message while the socket is still opening, whose `hello` calls `opened`. */
export function market(user: MarketUser): (msg: object) => void {
  users.add(user);
  socket ??= openSocket("/ws/market", {
    frame: (header, arrow) => {
      for (const one of users) one.frame(header, arrow);
    },
    opened: () => {
      for (const one of users) one.opened();
    },
    down: (terminal) => {
      closed ||= terminal;
      for (const one of users) one.down?.(terminal);
    },
  });
  return (msg) => socket?.send(msg);
}
