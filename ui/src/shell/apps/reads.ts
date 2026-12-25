// The nodes the Plugins sheet draws, read once for every part of it.
import { useEffect, useMemo } from "react";
import { Refused, useNode, type LinkNode } from "@taji/plugin";
import type { Freshness } from "@taji/kit/connections/fresh";
import type { DeskRow } from "@taji/kit/shell/layout";
import type { components } from "@taji/wire";
import { detectAgents } from "../../connections/AgentApps";
import { rankApps, type Platform } from "../../connections/apps";
import type { Carded, CardsData } from "../../connections/Cards";
import type { ChannelRow } from "../../connections/Channels";
import { aboutOf, providers, type CoverageNode, type DownProvider, type PanelsNode } from "../../connections/model";
import type { RemoteNode } from "../../connections/Remote";
import { refusal, type FormsNode } from "../../link/forms";
import { toolsOf, type Offer, type Row, type Tool } from "./model";
import { connections, openings } from "./store";

export type VoiceRow = components["schemas"]["VoiceProvider"];

/** The kernel's own sentence for a refused read. */
export const reasonOf = (error: Error) => (error instanceof Refused ? refusal(error.status, error.body) : error.message);

/** How one read stands before its answer: out, or refused, `what` naming what Taji could not read. */
const wait = (what: string, read: { data: unknown; error: Error | null; pending: boolean }) => ({
  reading: read.pending,
  refused: read.error && read.data === undefined ? `Taji could not read ${what}: ${reasonOf(read.error)}` : null,
});
export type Wait = ReturnType<typeof wait>;

/** The opening agent apps were last looked for in. */
let detected = 0;

export type Reads = ReturnType<typeof useReads>;
export function useReads() {
  // An agent app installed since Taji started is listed.
  useEffect(() => {
    if (detected === openings()) return;
    detected = openings();
    detectAgents();
  }, []);
  const read = useNode<Row[]>("plugins");
  const index = useNode<Offer[]>("plugins/index");
  const panels = useNode<PanelsNode>("data/panels").data;
  const coverage = useNode<CoverageNode>("data/coverage");
  const formsRead = useNode<FormsNode>("link/forms");
  const forms = formsRead.data?.forms;
  const link = useNode<LinkNode>("link").data;
  const down = useNode<{ down: DownProvider[] }>("data/liveness").data?.down;
  const fresh = useNode<Freshness>("data/freshness").data;
  const agent = useNode<{ platforms: Platform[] | null }>("agent");
  const channelsRead = useNode<ChannelRow[]>("channels");
  const channels = channelsRead.data ?? [];
  const voicesRead = useNode<VoiceRow[]>("voice");
  const voices = voicesRead.data ?? [];
  const phoneForm = forms?.find((one) => one.post?.route === "remote/link");
  const phoneRead = useNode<RemoteNode>(phoneForm ? "remote" : null);
  const phone = phoneRead.data;
  const desk = useNode<DeskRow[]>("desks").data?.find((one) => one.active)?.id ?? null;

  const plugins = read.data as (Row & Carded)[] | undefined;
  const offered = coverage.data && forms && plugins;
  const rows = useMemo(() => (offered ? providers(coverage.data!, link, forms, plugins, down) : null), [offered, coverage.data, link, forms, plugins, down]);
  /** The plugins with a row of their own under another category: providers, channels, the phone's link, voices. */
  const connects = useMemo(
    () => new Set([...(rows ?? []).map((row) => row.key), ...channels.map((row) => row.id), ...voices.map((row) => row.id), ...(phoneForm ? [phoneForm.plugin] : [])]),
    [rows, channels, voices, phoneForm],
  );
  /** A plugin's `[card]` line, else its manifest's `about`, as Connections says it. */
  const lineOf = (row: { id: string; card?: { value?: string } | null }) => row.card?.value || (panels ? aboutOf(panels, row.id) : "");
  const unset = index.error instanceof Refused && (index.error.body as { error?: unknown } | null)?.error === "no_registry";
  const tools: Tool[] = toolsOf(plugins ?? [], index.data ?? [], connects, lineOf);
  const cards: CardsData = {
    rows,
    link,
    forms: forms ?? [],
    formsRefused: formsRead.error && !forms ? formsRead.error : null,
    plugins,
    panels,
    fresh: fresh?.rows ?? [],
    delays: fresh?.delays ?? {},
    onOpen: connections,
  };
  const waits = { tools: wait("its plugins", read), forms: wait("its link forms", formsRead), offers: wait("what your providers offer", coverage) };
  const offers: Wait = { reading: !rows, refused: waits.forms.refused ?? waits.offers.refused ?? waits.tools.refused };
  return {
    plugins,
    /** Each category's reads, out or refused, and the phone's. */
    waits: { tools: waits.tools, brokers: offers, data: offers, agents: wait("your agent apps", agent), phone: wait("Remote Control", phoneRead), reach: wait("its channels", channelsRead), voice: wait("its voice providers", voicesRead) },
    /** The index's refusal, but that no registry is set up: `unset`. */
    indexRefused: unset ? null : index.error,
    unset,
    tools,
    cards,
    connects,
    lineOf,
    agents: rankApps(agent.data?.platforms ?? []),
    channels,
    voices,
    phone,
    desk,
  };
}
