// The chat's options by the composer, as the agent serves them (`agent/start`'s `config` and its `config` frames):
// the mode picker (Plan first where the agent has a collaboration mode, as Codex does) and the model picker, the model,
// its effort and its switches in one popover, as Claude Code's `/model` and `/fast`. A change applies at once, mid-turn
// too; the picks of model, effort, the switches and a mode (never Plan) are kept per agent and sent on every start.
import { Popover } from "@base-ui/react/popover";
import { Check } from "lucide-react";
import { useId, useState } from "react";
import Segmented from "@taji/kit/ui/Segmented";
import { keyLabel, useKeymap } from "@taji/kit/shell/keymap";
import { keep, setting } from "@taji/plugin";
import { PopoverPop, PopoverTrigger, SelectItem } from "@taji/kit/ui/Pop";
import { usePicked } from "@taji/kit/ui/picked";
import { Dropdown, Updown } from "@taji/kit/ui/Select";
import Switch from "@taji/kit/ui/Switch";

export type Value = string | boolean;
/** ACP's `SessionConfigOption` as the kernel serves it: groups flattened, never a bypass or full-access mode. */
type ConfigOption = {
  id: string;
  name: string;
  description?: string | null;
  category?: string | null;
  type: "select" | "boolean";
  currentValue: Value;
  options?: { value: string; name: string; description?: string | null }[];
};
export type Config = ConfigOption[];
/** Option sets in order, each `agent/config`. */
export type Sets = [string, Value][];

const configKey = (agent: string) => `taji.agent.config.${agent}`;
/** The categories of a model's options beside its effort: ACP's `speed` is a fast mode (Claude Code's), in an adapter's older words a `model_config` too. */
export const MODEL_OPTIONS = ["model_config", "speed"];
const KEPT = ["model", "thought_level", ...MODEL_OPTIONS];

/** The picks a new chat of `agent` starts with: `agent/start`'s `config`. */
export const keptConfig = (agent: string) => setting<Record<string, Value>>(configKey(agent), {});

/** A confirmed set kept for the agent's next start: a model option, or a mode other than Plan. */
export function keepPick(agent: string, option: ConfigOption, value: Value) {
  if (!KEPT.includes(option.category ?? "") && !(option.id === "mode" && value !== "plan")) return;
  keep(configKey(agent), { ...keptConfig(agent), [option.id]: value });
}

const nameOf = (option: ConfigOption | undefined) => option?.options?.find((one) => one.value === option.currentValue)?.name ?? String(option?.currentValue ?? "");

/**
 * The mode picker's rows, each with the sets it takes, and the row in effect. Where the agent has a `collaboration_mode`
 * with `plan`, Plan leads: it sets that and leaves the mode, and a mode picked sets `collaboration_mode` back to `default`.
 */
export function modeRows(config: Config): { rows: { value: string; label: string; description?: string | null; sets: Sets }[]; current: string | null } {
  const mode = config.find((one) => one.id === "mode");
  const collab = config.find((one) => one.id === "collaboration_mode");
  const plan = collab?.options?.find((one) => one.value === "plan");
  const rows = [
    ...(plan ? [{ value: "plan", label: plan.name, description: plan.description, sets: [["collaboration_mode", "plan"]] as Sets }] : []),
    ...(mode?.options ?? []).map((one) => ({ value: one.value, label: one.name, description: one.description, sets: [["mode", one.value], ...(plan ? [["collaboration_mode", "default"]] : [])] as Sets })),
  ];
  const current = plan && collab?.currentValue === "plan" ? "plan" : mode ? String(mode.currentValue) : null;
  return { rows, current };
}

/** The row after the one in effect, wrapping: Shift+Tab's. */
export function nextMode(config: Config): Sets | null {
  const { rows, current } = modeRows(config);
  if (rows.length < 2) return null;
  return rows[(rows.findIndex((row) => row.value === current) + 1) % rows.length]!.sets;
}

export function ModePicker({ config, onSet }: { config: Config; onSet: (sets: Sets) => void }) {
  useKeymap();
  const { rows, current } = modeRows(config);
  if (!rows.length || current === null) return null;
  return (
    <Dropdown
      className={current === "plan" ? "cp-mode cp-plan" : "cp-mode"}
      eid="agent.mode"
      label="Mode"
      tip={`Mode (${keyLabel("mode")})`}
      tipSide="top"
      value={current}
      options={rows.map((row) => ({ value: row.value, label: row.label }))}
      onValueChange={(value) => onSet(rows.find((row) => row.value === value)!.sets)}
    >
      {rows.map((row) => (
        <SelectItem key={row.value} value={row.value} className="cp-mode-item" data-eid={`agent.mode.${row.value}`}>
          <span className="cp-mode-text">
            <span>{row.label}</span>
            {row.description && <span>{row.description}</span>}
          </span>
        </SelectItem>
      ))}
    </Dropdown>
  );
}

/** A one-of-N option as a segmented control: the model's effort, or an on/off the agent sends as two words. */
function Segments({ option, onSet }: { option: ConfigOption; onSet: (sets: Sets) => void }) {
  const [picked, pick] = usePicked(String(option.currentValue), (value) => onSet([[option.id, value]]));
  return (
    <div className="cp-models-row" data-eid={`agent.model.${option.id}`}>
      <span className="cp-models-k">{option.name}</span>
      <Segmented aria-label={option.name} value={picked} onValueChange={pick} options={(option.options ?? []).map((one) => ({ value: one.value, label: one.name }))} />
    </div>
  );
}

/** The model's name, its effort and `↯` while fast mode is on (the effort gives way in a narrow panel), opening the
 *  models, the effort and each switch in sections, held inside the panel. */
export function ModelPicker({ config, onSet }: { config: Config; onSet: (sets: Sets) => void }) {
  const [panel, setPanel] = useState<Element | null>(null);
  const named = useId();
  const model = config.find((one) => one.category === "model");
  if (!model?.options?.length) return null;
  const effort = config.find((one) => one.category === "thought_level");
  const configs = config.filter((one) => MODEL_OPTIONS.includes(one.category ?? ""));
  const fast = configs.some((one) => one.id.startsWith("fast") && (one.currentValue === true || one.currentValue === "on"));
  return (
    <Popover.Root>
      <PopoverTrigger ref={(trigger: HTMLElement | null) => setPanel(trigger?.closest(".agent") ?? null)} className="select cp-model" data-eid="agent.model" aria-labelledby={`${named}-word ${named}-shown`}>
        {/* Named "Model" then the words shown, which a name must hold (WCAG 2.5.3). */}
        <span id={`${named}-word`} hidden>
          Model
        </span>
        <span className="select-v" id={`${named}-shown`}>
          {nameOf(model)}
          {effort && <span className="cp-model-effort"> {nameOf(effort)}</span>}
          {fast && " ↯"}
        </span>
        <Updown />
      </PopoverTrigger>
      <PopoverPop side="top" align="end" collisionBoundary={panel ?? "clipping-ancestors"} className="cp-models" data-eid="agent.model.pop">
            <div className="cp-models-sec">
              <span className="cp-models-k">{model.name}</span>
              <div className="cp-models-list" role="radiogroup" aria-label={model.name}>
                {model.options.map((one) => (
                  <button
                    key={one.value}
                    type="button"
                    role="radio"
                    className="cp-models-item"
                    data-eid={`agent.model.${one.value}`}
                    aria-checked={one.value === model.currentValue}
                    onClick={() => onSet([[model.id, one.value]])}
                  >
                    <span>
                      <b>{one.name}</b>
                      {one.description && <span>{one.description}</span>}
                    </span>
                    {one.value === model.currentValue && <Check size={16} strokeWidth={1.75} />}
                  </button>
                ))}
              </div>
            </div>
            {effort?.options?.length ? <Segments option={effort} onSet={onSet} /> : null}
            {configs.map((one) =>
              one.type === "boolean" ? (
                <div key={one.id} className="cp-models-row cp-models-switch">
                  <span>
                    <b>{one.name}</b>
                    {one.description && <span>{one.description}</span>}
                  </span>
                  <Switch on={one.currentValue === true} label={one.name} eid={`agent.model.${one.id}`} onValueChange={(on) => onSet([[one.id, on]])} />
                </div>
              ) : (
                <Segments key={one.id} option={one} onSet={onSet} />
              ),
            )}
      </PopoverPop>
    </Popover.Root>
  );
}
