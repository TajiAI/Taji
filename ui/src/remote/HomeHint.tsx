// Once, over the app's foot in a phone's browser: adding Taji to the Home Screen. iOS has no prompt a page can call, so
// its two taps are words; Chrome for Android's own prompt, saved from `beforeinstallprompt`, is behind Add. Never in the
// Home Screen app itself, and not while a link form or the conversation is open: all dock to the foot.
import { useEffect, useId, useState } from "react";
import { Button } from "@taji/kit/liquikit/button";
import Card from "@taji/kit/ui/Card";
import { useAgentAt } from "../agent/place";
import { useLinkOpen } from "../link/Sheet";
import { installed } from "./unbooted";
import "./phone.css";

type InstallPrompt = Event & { prompt(): Promise<void> };

// Once per device, not per kernel: the mark lives in this browser. Storage can throw (a private tab, a blocked site);
// a failed read shows the card, a failed write is dropped.
const SEEN = "taji.remote.home";
function seen(): boolean {
  try {
    return localStorage.getItem(SEEN) !== null;
  } catch {
    return false;
  }
}
function see(): void {
  try {
    localStorage.setItem(SEEN, "1");
  } catch {
    // The card shows again next time.
  }
}

// Saved from the page's start: the event can fire before the card mounts.
let saved: InstallPrompt | null = null;
const heard = new Set<() => void>();
addEventListener("beforeinstallprompt", (event) => {
  event.preventDefault();
  saved = event as InstallPrompt;
  heard.forEach((hear) => hear());
});

export default function HomeHint() {
  const [prompt, setPrompt] = useState(saved);
  const [shut, setShut] = useState(() => seen() || installed());
  const title = useId();
  const linking = useLinkOpen();
  const chatting = useAgentAt() === "float";
  useEffect(() => {
    const hear = () => setPrompt(saved);
    heard.add(hear);
    return () => void heard.delete(hear);
  }, []);
  const agent = navigator.userAgent;
  const ios = /iPhone|iPad/.test(agent);
  if (shut || linking || chatting || !(ios || (agent.includes("Android") && prompt))) return null;

  const done = () => {
    setShut(true);
    see();
  };
  const add = async () => {
    // Single use: dropped before the prompt answers.
    const asked = prompt!;
    saved = null;
    setPrompt(null);
    await asked.prompt();
    done();
  };
  return (
    <Card className="home-hint" role="region" aria-labelledby={title} data-eid="phone.home">
      <div className="hh-body">
        <p className="hh-title" id={title}>
          Add Taji to your Home Screen
        </p>
        {ios && <p className="hh-line">Add to Home Screen is in Safari's Share menu.</p>}
      </div>
      <div className="hh-acts">
        <Button size="small" type="button" onClick={done} data-eid="phone.home.later">
          Not now
        </Button>
        {!ios && (
          <Button variant="prominent" size="small" type="button" onClick={() => void add()} data-eid="phone.home.add">
            Add
          </Button>
        )}
      </div>
    </Card>
  );
}
