// The window's composer: the thread's one composer (`thread.aui.tsx` `Composer`) at
// the canvas's foot, drawn while the conversation is not on screen in this page. Both are composers of the one thread
// under `<Chat>`, so the draft is the same. Hiding (`taji.composer.hide`, on by default) keeps it below the foot, the
// agent's orb at the foot in its place, until the orb is pressed (`hiding.tsx`); it then lies over the canvas, so its box
// and row share a Taji glass plate, and with Hiding off they sit bare on the frame's ground.
import { Menu } from "@base-ui/react/menu";
import { Check } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { type ComponentProps, createContext, useContext, useEffect, useEffectEvent, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { flushSync } from "react-dom";
import { onSettings, useNode } from "@taji/plugin";
import Float from "@taji/kit/ui/Float";
import { drawer } from "@taji/kit/shell/motion";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import { MenuPop } from "@taji/kit/ui/Pop";
import Said from "@taji/kit/ui/Said";
import { Updown } from "@taji/kit/ui/Select";
import { Composer } from "@/components/assistant-ui/elements/thread.aui";
import { useChat } from "../agent/Chat";
import { chosenAgent, useChats } from "../agent/chats";
import { AttachActs, ComposerBeside, ComposerChips, ComposerOver, ComposerTriggers, drawnComposer, onAskPrompt } from "../agent/composer";
import { useVoice, VoiceToggle } from "../agent/VoiceLayer";
import type { Hand } from "../link/flows";
import { COMPOSER_HIDE, dockAtFoot, HidingMenu, useHiding } from "./hiding";
import KernelStrip from "./KernelStrip";
import { LiveOrb } from "./Orb";
import { useSaid } from "./Phone";
import { DangerConfirm } from "./LeftBar";
import "./prompt.css";

const Plated = (props: ComponentProps<typeof Float>) => <Float corner="--r-plate" {...props} />;

/** Shows the conversation where it last was (`Frame`). */
const Shows = createContext<() => void>(() => {});

export default function Prompt({ conversation, onShow }: { conversation: boolean; onShow: () => void }) {
  useKeymap();
  const { said, refused } = useChat();
  const orbSays = useSaid().said.kind;
  const still = useReducedMotion() ?? false;
  const root = useRef<HTMLDivElement>(null);
  const plate = useRef<HTMLDivElement>(null);
  // A draft does not hold it: a click out hides it and keeps the draft. Its menus and the confirm are
  // its React children, portaled, so their focus and pointer reach it as its own.
  // An on session keeps a shown composer shown, its voice toggle at hand.
  const voicing = useVoice().state.at !== "off";
  const hiding = useHiding({
    key: COMPOSER_HIDE,
    root,
    off: conversation,
    skip: "textarea",
    held: voicing,
  });
  const { hide, shown } = hiding;
  const orb = useRef<HTMLButtonElement>(null);
  // A hidden dock's handle takes the foot's middle; the orb then lies at its right quarter.
  const aside = useSyncExternalStore(onSettings, dockAtFoot);
  const open = () => {
    if (!conversation) flushSync(hiding.reveal);
    drawnComposer("field")?.focus({ preventScroll: true });
  };
  const Plate = hide ? Plated : "div";
  // The conversation's composer is the one drawn while it is on screen; else the window's comes up first.
  const asked = useEffectEvent(open);
  useEffect(() => onAskPrompt(asked), []);
  // The conversation shown takes the composer away; it comes back hidden, and the form's unmount fires no blur. With voice
  // on it comes back shown: it then holds the session's only controls.
  useEffect(() => {
    if (conversation) hiding.drop();
    else if (voicing) hiding.reveal();
  }, [conversation]);
  // Voice turned on shows the conversation once; closing it afterwards leaves voice on.
  useEffect(() => {
    if (voicing && !conversation) onShow();
  }, [voicing]);

  const components = useMemo(
    () => ({ placeholder: "Ask, or type / for commands", ComposerStart: AttachActs, ComposerTop: ComposerChips, ComposerTrigger: ComposerTriggers, ComposerAbove: ComposerOver, ComposerExtra: Acts, sendRefused: refused }),
    [refused],
  );

  return (
    <div className="prompt" ref={root} data-hide={hide || undefined}>
      {!conversation && (
        <motion.div className="prompt-slide" initial={false} animate={{ y: shown ? 0 : "100%" }} transition={still ? { duration: 0 } : drawer()}>
          <Plate
            ref={plate}
            className="prompt-plate"
            data-eid="prompt"
            inert={!shown}
            // The field keeps the system's own menu (paste, spelling).
            {...hiding.over}
          >
            <Shows.Provider value={onShow}>
              <Composer components={components} />
            </Shows.Provider>
            <HidingMenu hiding={hiding} eid="prompt.menu" item="prompt.hide" side="top" anchor={() => (shown ? plate.current : orb.current)} />
          </Plate>
        </motion.div>
      )}
      {hide && !conversation && (
        <button
          type="button"
          ref={orb}
          className="prompt-orb"
          data-eid="prompt.orb"
          data-shown={shown || undefined}
          data-aside={aside || undefined}
          aria-label="Open the composer"
          data-tip="Ask, or type / for commands"
          {...tipKeys("prompt")}
          inert={shown}
          onClick={open}
          onPointerDownCapture={hiding.over.onPointerDownCapture}
          onContextMenu={hiding.over.onContextMenu}
        >
          <LiveOrb size={40} live={!shown} working={orbSays === "working"} link={orbSays === "link"} />
        </button>
      )}
      {hide && !conversation && <KernelStrip />}
      <Said className="said-unseen" data-eid="prompt.said" said={said} />
    </div>
  );
}

/** The right end of the row under the box: the model and mode pickers and the ring, the agent, the chat, the voice. */
function Acts() {
  return (
    <>
      <ComposerBeside />
      <AgentAct />
      <ThreadAct />
      <VoiceToggle />
    </>
  );
}

/** The agent a question goes to: a menu of the installed agents when there are two or more, else its name, which shows
 *  the conversation (its connect state while none is installed). Another agent picked while the running one holds
 *  chats asks first: starting it stops them. */
function AgentAct() {
  const { agents, phase, name, start } = useChat();
  const onShow = useContext(Shows);
  const hands = useNode<{ hands?: Hand[] }>("agent").data?.hands ?? [];
  const [asked, setAsked] = useState<string | null>(null);
  const current = phase.at === "pick" ? chosenAgent(agents) : phase.agent;
  const installed = (agents ?? []).filter((one) => one.installed);
  const label = current ? name(current) : "Connect an agent";
  if (installed.length < 2)
    return (
      <button type="button" className="select prompt-agent" data-eid="prompt.agent" onClick={onShow}>
        <span className="select-v">{label}</span>
      </button>
    );
  const running = hands.find((hand) => hand.agent !== asked)?.agent ?? null;
  const pick = (agent: string) => {
    if (agent === current) return;
    if (hands.some((hand) => hand.agent !== agent)) return setAsked(agent);
    void start(agent);
  };
  return (
    <>
      <Menu.Root>
        <Menu.Trigger className="select prompt-agent" data-eid="prompt.agent" aria-label={`Agent: ${label}`}>
          <span className="select-v">{label}</span>
          <Updown />
        </Menu.Trigger>
        <MenuPop side="top" align="end" data-eid="prompt.agent.menu">
          <Menu.RadioGroup<string | null> value={current} onValueChange={(next) => next && pick(next)}>
            {(agents ?? []).map((agent) => (
              <Menu.RadioItem key={agent.id} className="tb-item tb-item--check" value={agent.id} disabled={!agent.installed} closeOnClick data-eid={`prompt.agent.${agent.id}`} data-tip={agent.why ?? undefined}>
                <Menu.RadioItemIndicator className="tb-check" keepMounted>
                  <Check size={16} strokeWidth={1.75} aria-hidden="true" />
                </Menu.RadioItemIndicator>
                {agent.name}
              </Menu.RadioItem>
            ))}
          </Menu.RadioGroup>
        </MenuPop>
      </Menu.Root>
      <DangerConfirm
        open={asked !== null}
        onClose={() => setAsked(null)}
        eid="prompt.agent"
        title={`Switch to ${asked ? name(asked) : ""}?`}
        words={`${running ? name(running) : "The running agent"}'s conversations will stop.`}
        keepWord="Keep"
        goWord="Switch"
        onGo={() => {
          const agent = asked!;
          setAsked(null);
          void start(agent);
        }}
      />
    </>
  );
}

/** The current chat's title; a press shows the conversation. */
function ThreadAct() {
  const { deskId, session } = useChat();
  const onShow = useContext(Shows);
  const title = useChats(deskId).find((one) => one.session === session)?.title ?? "New conversation";
  return (
    <button type="button" className="select prompt-thread" data-eid="prompt.thread" aria-label={`Conversation: ${title}`} onClick={onShow}>
      <span className="select-v">{title}</span>
    </button>
  );
}
