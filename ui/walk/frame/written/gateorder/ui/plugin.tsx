// `pane_gate.sh`'s ordering pane: Place stages a synthetic limit buy on the picked equity account, then places it, and
// draws each answer, the place's approval id beside it; Place again places that draft once more.
import { useState } from "react";
import { definePlugin, draft, usePickedAccount } from "@taji/plugin";

const STAGE = { symbol: "equity:SPY", side: "Buy", price: "1.00", spot: "1.00", qty: "1" };

type Said = { status: number; body: unknown };
const answered = (call: Promise<Said>): Promise<Said> => call.catch((e: { status?: number; body?: unknown }) => ({ status: e.status ?? 0, body: e.body ?? String(e) }));
const words = (said: Said) => `${said.status} ${JSON.stringify(said.body)}`;

function Board() {
  const account = usePickedAccount("equity");
  const [rev, setRev] = useState<string | null>(null);
  const [staged, setStaged] = useState("not staged");
  const [placed, setPlaced] = useState("not placed");
  const [again, setAgain] = useState("not placed again");
  const [approval, setApproval] = useState("");
  const place = async () => {
    if (account === null) return setStaged("no account");
    const stage = await answered(draft(account.id, "stage", STAGE));
    setStaged(words(stage));
    const next = (stage.body as { rev?: string } | null)?.rev ?? null;
    setRev(next);
    const sent = await answered(draft(account.id, "place", { rev: next }));
    setPlaced(words(sent));
    setApproval(String((sent.body as { approval?: string } | null)?.approval ?? ""));
  };
  const placeAgain = async () => {
    if (account === null) return setAgain("no account");
    setAgain(words(await answered(draft(account.id, "place", { rev }))));
  };
  return (
    <div>
      <p data-eid="gateorder.account">{account?.id ?? "none"}</p>
      <button type="button" data-eid="gateorder.place" onClick={() => void place()}>
        Place
      </button>
      <button type="button" data-eid="gateorder.again" onClick={() => void placeAgain()}>
        Place again
      </button>
      <p data-eid="gateorder.staged">{staged}</p>
      <p data-eid="gateorder.placed">{placed}</p>
      <p data-eid="gateorder.approval">{approval}</p>
      <p data-eid="gateorder.again.said">{again}</p>
    </div>
  );
}

export default definePlugin({ id: "gateorder", panes: [{ kind: "gateorder.board", label: "Order", Body: Board }] });
