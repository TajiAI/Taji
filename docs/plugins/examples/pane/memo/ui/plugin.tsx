import { definePlugin, useNode } from "@taji/plugin";

function Memo() {
  const memo = useNode<{ text: string }>("memo");
  return <p style={{ padding: 12 }}>{memo.data?.text ?? "No memo yet"}</p>;
}

export default definePlugin({ id: "memo", panes: [{ kind: "memo.view", label: "Memo", Icon: () => <i />, Body: Memo }] });
