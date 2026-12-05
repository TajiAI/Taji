// Handing a flow to the user's agent: pick one (a dropdown with two or more installed) and Ask. The sheet's Hand and the first-link board draw it.
import { useState } from "react";
import { useNode, verb } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import { Dropdown } from "@taji/kit/ui/Select";
import { refusal } from "./forms";
import type { Flow, Hand } from "./flows";
import antigravity from "../art/logos/antigravity.svg";
import claude from "../art/logos/claude.svg";
import codex from "../art/logos/codex.svg";
import cursor from "../art/logos/cursor.svg";
import grok from "../art/logos/grok.svg";
import muse from "../art/logos/muse.svg";

// The agents' marks by id, as files: `art/marks.ts` globs the plugins' marks, which bun's test runner cannot import.
export const AGENT_LOGOS: Record<string, string> = { claude, codex, antigravity, grok, cursor, muse };

export type AgentRow = { id: string; name: string; installed: boolean; last: boolean };

/** The installed agents Ask may hand a flow to; none where the flow has no prompt. */
export function useAgents(flow: Flow | undefined) {
  return useNode<AgentRow[]>(flow?.prompt ? "agent/adapters" : null).data?.filter((one) => one.installed);
}

/**
 * The pick and Ask. The pick starts on the user's last-used agent (else the first installed). A 200 is `onAsked` with
 * the hand-off it started; a refusal's reason goes to `onRefused`. `eid` prefixes `.pick`, `.pick.list`, `.pick.<id>`, `.one` and `.ask`.
 */
export default function Ask({
  flow,
  rows,
  eid,
  onAsked,
  onRefused,
}: {
  flow: Flow;
  rows: AgentRow[];
  eid: string;
  onAsked: (hand: Hand) => void;
  onRefused: (reason: string) => void;
}) {
  const [picked, pick] = useState<string | null>(null);
  const agent = rows.find((one) => one.id === picked) ?? rows.find((one) => one.last) ?? rows[0];
  const [starting, setStarting] = useState(false);
  if (!agent) return null;
  // A first launch downloads the adapter (up to minutes): the press is held, never disabled, until the kernel answers.
  const ask = async () => {
    if (starting) return;
    setStarting(true);
    const answer = await verb("flow/hand", { flow: flow.form, agent: agent.id }).finally(() => setStarting(false));
    if (answer.status !== 200) return onRefused(refusal(answer.status, answer.body));
    onAsked({
      session: (answer.body as { session: string }).session,
      agent: agent.id,
      name: agent.name,
      state: "working",
      why: null,
      last: null,
      flow: flow.form,
    });
  };
  const face = (one: AgentRow) => (
    <span className="ls-hand-agent">
      <img className="ls-hand-mark" src={AGENT_LOGOS[one.id]} alt="" />
      {one.name}
    </span>
  );
  return (
    <span className="ls-hand-row">
      {rows.length > 1 ? (
        <Dropdown
          className="ls-hand-pick"
          eid={`${eid}.pick`}
          listEid={`${eid}.pick.list`}
          label="Agent"
          value={agent.id}
          face={face(agent)}
          options={rows.map((one) => ({ value: one.id, label: face(one), eid: `${eid}.pick.${one.id}` }))}
          onValueChange={pick}
          disabled={starting}
        />
      ) : (
        <span className="ls-hand-one" data-eid={`${eid}.one`}>
          {face(agent)}
        </span>
      )}
      <Button size="small" type="button" aria-busy={starting} aria-disabled={starting} data-eid={`${eid}.ask`} onClick={() => void ask()}>
        {starting && <i className="spin" aria-hidden="true" />}
        {starting ? `Starting ${agent.name}…` : "Ask"}
      </Button>
    </span>
  );
}
