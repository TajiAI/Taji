// Taji's WhatsApp sidecar: one Baileys linked device of the user's own number, driven by the `taji-whatsapp` arm
// over JSON lines. Run as `taji-whatsapp <auth dir>`.
//   stdin:  {"cmd":"login","phone"?} | {"cmd":"send","to","text","image_b64"?} | {"cmd":"logout"} | {"cmd":"quit"}
//   stdout: {"type":"qr","data"} | {"type":"code","data"} | {"type":"linked","jid","e164"} | {"type":"status","state"}
//           | {"type":"message","id","chat","sender","fromMe","text","ts"} | {"type":"sent","id"}
//           | {"type":"sent","error","refused"?}
// `login` connects the auth dir, emitting `qr` while it has no session; after the first open it reconnects by
// the monitor's rules until `quit`. Each `send` is answered by one `sent`, in order.
//
// The session setup, credential backup, login and reconnect rules, inbound filters and echo id cache are copied
// from OpenClaw's `extensions/whatsapp` (session.ts, auth-store.ts, creds-persistence.ts, connection-controller.ts,
// reconnect.ts, auto-reply/monitor.ts, inbound/dedupe.ts, inbound/message-normalization.ts,
// inbound/message-delivery.ts, inbound/socket-session.ts, image-preview.ts, targets-runtime.ts), under its licence:
//
// MIT License
//
// Copyright (c) 2026 OpenClaw Foundation
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

import { closeSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, writeFileSync, writeSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { format } from "node:util";
import {
  BufferJSON,
  type ConnectionState,
  type ReachoutTimelockState,
  S_WHATSAPP_NET,
  type WAMessage,
  type WAMessageContent,
  type WASocket,
  WAMessageStubType,
  extractMessageContent,
  fetchLatestBaileysVersion,
  generateMessageIDV2,
  isHostedLidUser,
  isHostedPnUser,
  isJidBroadcast,
  isJidGroup,
  isJidNewsletter,
  isJidStatusBroadcast,
  jidDecode,
  jidEncode,
  jidNormalizedUser,
  makeCacheableSignalKeyStore,
  makeWASocket,
  useMultiFileAuthState,
} from "baileys";

declare const TAJI_VERSION: string | undefined;
const VERSION = typeof TAJI_VERSION === "string" ? TAJI_VERSION : "dev";

const LOGGED_OUT = 401;
const TIMED_OUT = 408;
const CONFLICT = 440;
const RESTART_REQUIRED = 515;
export const RECONNECT = { initialMs: 2_000, maxMs: 30_000, factor: 1.8, jitter: 0.25, maxAttempts: 12 };
const HEARTBEAT_MS = 60_000;
const SOCKET_TIMING = { keepAliveIntervalMs: 25_000, connectTimeoutMs: 60_000, defaultQueryTimeoutMs: 60_000 };
export const OUTBOUND_TTL_MS = 20 * 60_000;
const OUTBOUND_MAX = 5000;
export const APPEND_MAX_AGE_MS = 20 * 60_000;
const APPEND_RECENT_GRACE_MS = 60_000;

export type Event =
  | { type: "qr"; data: string }
  | { type: "code"; data: string }
  | { type: "linked"; jid: string; e164: string }
  | { type: "status"; state: "open" | "reconnecting" | "logged_out" | "conflict" }
  | { type: "message"; id: string; chat: string; sender: string; fromMe: boolean; text: string; ts: number }
  | { type: "sent"; id: string }
  | { type: "sent"; error: string; refused?: true };

/** WhatsApp said no to a send, as against not reaching it. */
class Refused extends Error {}

export function computeBackoff(attempt: number, random = Math.random): number {
  const base = Math.min(RECONNECT.maxMs, RECONNECT.initialMs * RECONNECT.factor ** Math.max(attempt - 1, 0));
  return Math.min(RECONNECT.maxMs, Math.round(base + base * RECONNECT.jitter * random()));
}

/** OpenClaw's dedupe cache: `check` records a key, `peek` answers whether it is unexpired. */
export class Dedupe {
  private readonly at = new Map<string, number>();
  constructor(
    private readonly ttlMs: number,
    private readonly maxSize: number,
  ) {}

  check(key: string, now = Date.now()): void {
    this.at.delete(key);
    this.at.set(key, now);
    for (const old of this.at.keys()) {
      if (this.at.size <= this.maxSize) break;
      this.at.delete(old);
    }
  }

  peek(key: string, now = Date.now()): boolean {
    const at = this.at.get(key);
    if (at === undefined) return false;
    if (now - at >= this.ttlMs) {
      this.at.delete(key);
      return false;
    }
    return true;
  }
}

/** The echo cache's key: hosted domains collapse before device stripping, as Baileys' `cleanMessage` does. */
export function messageKey(remoteJid: string, messageId: string): string | null {
  const raw = remoteJid.trim();
  const hostedPhone = isHostedPnUser(raw);
  let jid: string;
  if (hostedPhone || isHostedLidUser(raw)) {
    const decoded = jidDecode(raw);
    if (!decoded) return null;
    jid = jidEncode(decoded.user, hostedPhone ? "s.whatsapp.net" : "lid");
  } else {
    jid = jidNormalizedUser(raw);
  }
  const id = messageId.trim();
  return jid && id && id !== "unknown" ? `${jid}:${id}` : null;
}

export class Outbound {
  private readonly cache = new Dedupe(OUTBOUND_TTL_MS, OUTBOUND_MAX);

  remember(remoteJid: string, id: string, now = Date.now()): void {
    const key = messageKey(remoteJid, id);
    if (key) this.cache.check(key, now);
  }

  /** Baileys exposes phone/LID aliases for direct chats only; never cross groups. */
  isEcho(remoteJid: string, id: string, alternate?: string | null, now = Date.now()): boolean {
    const key = messageKey(remoteJid, id);
    if (key && this.cache.peek(key, now)) return true;
    if (!alternate || isJidGroup(remoteJid)) return false;
    const alt = messageKey(alternate, id);
    return alt !== null && this.cache.peek(alt, now);
  }
}

export type Self = { pn: string; lid: string | null; e164: string };

export function selfOf(user: { id?: string; lid?: string } | undefined): Self | null {
  if (!user?.id) return null;
  const pn = jidNormalizedUser(user.id);
  const digits = jidDecode(pn)?.user;
  if (!digits) return null;
  return { pn, lid: user.lid ? jidNormalizedUser(user.lid) : null, e164: `+${digits}` };
}

/** The chat's phone-number form where Baileys offers one, so the self-chat is always `self.pn`. */
export function chatOf(key: { remoteJid?: string | null; remoteJidAlt?: string | null }, self: Self): string {
  const jid = jidNormalizedUser(key.remoteJid ?? "");
  const alt = key.remoteJidAlt ? jidNormalizedUser(key.remoteJidAlt) : null;
  if (jid === self.pn || jid === self.lid || alt === self.pn || (self.lid && alt === self.lid)) return self.pn;
  return alt && jid.endsWith("@lid") && alt.endsWith("@s.whatsapp.net") ? alt : jid;
}

export function textOf(message: WAMessageContent | null | undefined): string | undefined {
  const content = message ? extractMessageContent(message) : undefined;
  for (const candidate of [message, content]) {
    const text = candidate?.conversation ?? candidate?.extendedTextMessage?.text;
    if (text?.trim()) return text.trim();
  }
  return undefined;
}

export function timestampSeconds(value: unknown): number | undefined {
  if (typeof value === "number") return value;
  if (typeof value === "bigint") return Number(value);
  if (value && typeof value === "object" && "toNumber" in value) return (value as { toNumber(): number }).toNumber();
  return undefined;
}

/** An `append` replayed from before the connection: the last 20 minutes once history synced, else a minute's grace. */
export function isStaleAppend(
  type: string,
  tsSeconds: number | undefined,
  ctx: { now: number; connectedAtMs: number; synced: boolean },
): boolean {
  if (type !== "append") return false;
  const ms = (tsSeconds ?? 0) * 1000;
  const after = ctx.synced ? ctx.now - APPEND_MAX_AGE_MS : ctx.connectedAtMs - APPEND_RECENT_GRACE_MS;
  return ms < after;
}

/** One upserted message as the arm hears it, or null where OpenClaw's inbound path drops it. */
export function inbound(
  type: string,
  msg: WAMessage,
  ctx: { self: Self; outbound: Outbound; now: number; connectedAtMs: number; synced: boolean },
): Extract<Event, { type: "message" }> | null {
  if (type !== "notify" && type !== "append") return null;
  const id = msg.key?.id;
  const remoteJid = msg.key?.remoteJid;
  if (!id || !remoteJid) return null;
  if (isJidStatusBroadcast(remoteJid) || isJidBroadcast(remoteJid) || isJidGroup(remoteJid) || isJidNewsletter(remoteJid)) {
    return null;
  }
  // Baileys re-emits the decrypted copy under the same key after a placeholder resend.
  if (!msg.message && msg.messageStubType === WAMessageStubType.CIPHERTEXT) return null;
  const ts = timestampSeconds(msg.messageTimestamp);
  if (isStaleAppend(type, ts, ctx)) return null;
  const fromMe = Boolean(msg.key.fromMe);
  if (fromMe && ctx.outbound.isEcho(remoteJid, id, msg.key.remoteJidAlt, ctx.now)) return null;
  const text = textOf(msg.message);
  if (!text) return null;
  const chat = chatOf(msg.key, ctx.self);
  return { type: "message", id, chat, sender: fromMe ? ctx.self.pn : chat, fromMe, text, ts: ts ?? 0 };
}

export function toJid(to: string): string {
  const bare = to.replace(/^whatsapp:/i, "").trim();
  return bare.includes("@") ? bare : `${bare.replace(/\D/g, "")}@s.whatsapp.net`;
}

export function activeTimelock(state: ReachoutTimelockState | undefined, now = Date.now()): boolean {
  if (state?.isActive !== true) return false;
  const ends = state.timeEnforcementEnds?.getTime();
  return ends === undefined || !Number.isFinite(ends) || ends > now;
}

/** A PNG's IHDR width and height, which WhatsApp shows before the image loads. */
export function pngSize(png: Buffer): { width: number; height: number } | null {
  return png.length >= 24 && png.toString("ascii", 12, 16) === "IHDR"
    ? { width: png.readUInt32BE(16), height: png.readUInt32BE(20) }
    : null;
}

export type UnlinkSocket = Pick<WASocket, "query"> & { authState: { creds: { me?: { id: string } } } };

/**
 * Baileys' `logout` frame, sent through `query` so WhatsApp's reply is awaited: `logout` only sends it. `query`
 * throws on an `<error>` reply and resolves undefined when none comes within the query timeout.
 */
export async function removeDevice(sock: UnlinkSocket): Promise<void> {
  const jid = sock.authState.creds.me?.id;
  if (!jid) throw new Error("WhatsApp has no linked account");
  const reply = await sock.query({
    tag: "iq",
    attrs: { to: S_WHATSAPP_NET, type: "set", xmlns: "md" },
    content: [{ tag: "remove-companion-device", attrs: { jid, reason: "user_initiated" } }],
  });
  if (reply?.attrs?.type !== "result") throw new Error(`WhatsApp did not confirm the device's removal: ${JSON.stringify(reply?.attrs ?? null)}`);
}

export type PairingSocket = {
  authState: { creds: { registered: boolean } };
  requestPairingCode: (phone: string) => Promise<string>;
};

/** On a socket's first `qr` while unregistered, asks Baileys for one pairing code and emits it once. */
export function pairingRequester(
  sock: PairingSocket,
  phone: string | undefined,
  say: (event: Event) => void,
  onError: (err: unknown) => void = (err) => console.error(`WhatsApp pairing code failed: ${String(err)}`),
): () => Promise<void> {
  const digits = phone?.replace(/\D/g, "") ?? "";
  let asked = false;
  return async () => {
    if (!digits || asked || sock.authState.creds.registered) return;
    asked = true;
    try {
      const data = await sock.requestPairingCode(digits);
      if (data) say({ type: "code", data });
    } catch (err) {
      onError(err);
    }
  };
}

// Synchronous, so a line emitted just before `process.exit` still reaches the arm.
function emit(event: Event): void {
  writeSync(1, `${JSON.stringify(event)}\n`);
}

function statusOf(err: unknown): number | undefined {
  const e = err as { output?: { statusCode?: number }; status?: number; error?: { output?: { statusCode?: number } } };
  return e?.output?.statusCode ?? e?.status ?? e?.error?.output?.statusCode;
}

type ILogger = NonNullable<Parameters<typeof makeCacheableSignalKeyStore>[1]>;
const silent: ILogger = {
  level: "silent",
  child: () => silent,
  trace: () => {},
  debug: () => {},
  info: () => {},
  warn: () => {},
  error: () => {},
};

function writeAtomically(path: string, content: string, prefix: string): void {
  const temp = join(path, "..", `${prefix}.${process.pid}.${Date.now()}.tmp`);
  writeFileSync(temp, content, { mode: 0o600 });
  const fd = openSync(temp, "r");
  fsyncSync(fd);
  closeSync(fd);
  renameSync(temp, path);
}

function readJson(path: string): string | null {
  try {
    const raw = readFileSync(path, "utf8");
    JSON.parse(raw);
    return raw;
  } catch {
    return null;
  }
}

/** A session: the Baileys socket over the auth dir, its creds saved through a queue with a backup kept first. */
class Session {
  private saves: Promise<void> = Promise.resolve();
  readonly creds: string;
  readonly backup: string;

  constructor(readonly dir: string) {
    this.creds = join(dir, "creds.json");
    this.backup = join(dir, "creds.json.bak");
  }

  restoreFromBackup(): void {
    if (readJson(this.creds)) return;
    const backup = readJson(this.backup);
    if (backup) writeAtomically(this.creds, backup, ".creds.restore");
  }

  drained(): Promise<void> {
    return this.saves;
  }

  async open(onUpdate: (u: Partial<ConnectionState>, sock: WASocket) => void): Promise<WASocket> {
    mkdirSync(this.dir, { recursive: true, mode: 0o700 });
    await this.saves;
    this.restoreFromBackup();
    const { state } = await useMultiFileAuthState(this.dir);
    const { version } = await fetchLatestBaileysVersion();
    const sock = makeWASocket({
      auth: { creds: state.creds, keys: makeCacheableSignalKeyStore(state.keys, silent) },
      version,
      logger: silent,
      browser: ["Taji", "cli", VERSION],
      syncFullHistory: false,
      markOnlineOnConnect: false,
      ...SOCKET_TIMING,
    });
    sock.ev.on("creds.update", () => {
      this.saves = this.saves.then(() => {
        try {
          // Never clobber a good backup with a corrupted or truncated creds.json.
          const raw = readJson(this.creds);
          if (raw) writeAtomically(this.backup, raw, ".creds.backup");
        } catch {}
        writeAtomically(this.creds, JSON.stringify(state.creds, BufferJSON.replacer), ".creds");
      }).catch((err) => console.error(`WhatsApp creds save failed: ${String(err)}`));
    });
    sock.ev.on("connection.update", (u) => onUpdate(u, sock));
    return sock;
  }
}

function waitOpen(sock: WASocket, timeoutMs?: number): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer =
      timeoutMs === undefined
        ? undefined
        : setTimeout(() => reject(Object.assign(new Error("connect timed out"), { output: { statusCode: TIMED_OUT } })), timeoutMs);
    const handler = (u: Partial<ConnectionState>) => {
      if (u.connection === "open") {
        clearTimeout(timer);
        sock.ev.off("connection.update", handler);
        resolve();
      } else if (u.connection === "close") {
        clearTimeout(timer);
        sock.ev.off("connection.update", handler);
        reject(u.lastDisconnect?.error ?? new Error("Connection closed"));
      }
    };
    sock.ev.on("connection.update", handler);
  });
}

class Sidecar {
  private readonly session: Session;
  private readonly outbound = new Outbound();
  private sock: WASocket | null = null;
  private self: Self | null = null;
  private connectedAtMs = 0;
  private synced = false;
  private timelock: ReachoutTimelockState | undefined;
  private sends: Promise<void> = Promise.resolve();
  private stopping = false;
  private loggingIn = false;

  constructor(dir: string) {
    this.session = new Session(dir);
  }

  private async socket(phone?: string): Promise<WASocket> {
    let askCode: (() => Promise<void>) | undefined;
    const sock = await this.session.open((u, s) => {
      if (u.qr) {
        emit({ type: "qr", data: u.qr });
        askCode ??= pairingRequester(s, phone, (event) => {
          if (!this.stopping) emit(event);
        });
        void askCode();
      }
      if ("reachoutTimeLock" in u) this.timelock = u.reachoutTimeLock;
    });
    sock.ev.on("messages.upsert", ({ messages, type }) => {
      if (sock !== this.sock || !this.self) return;
      const now = Date.now();
      for (const msg of messages) {
        const event = inbound(type, msg, {
          self: this.self,
          outbound: this.outbound,
          now,
          connectedAtMs: this.connectedAtMs,
          synced: this.synced,
        });
        if (event) emit(event);
      }
    });
    return sock;
  }

  private async opened(sock: WASocket): Promise<void> {
    this.sock = sock;
    this.connectedAtMs = Date.now();
    // Preserve the first-link history floor if sync finishes during attachment.
    this.synced = sock.authState.creds.accountSyncCounter > 0;
    this.self = selfOf(sock.user);
    if (!this.self) throw new Error("WhatsApp opened with no account");
    await sock.sendPresenceUpdate("unavailable").catch(() => {});
    emit({ type: "linked", jid: this.self.pn, e164: this.self.e164 });
    emit({ type: "status", state: "open" });
  }

  /** OpenClaw's `waitForWhatsAppLoginResult`: 515 and 408 restart once each; 401 clears the session and asks once more. */
  async login(phone?: string): Promise<void> {
    if (this.loggingIn) return;
    this.loggingIn = true;
    const restarted = new Set<number>();
    let sock = await this.socket(phone);
    for (;;) {
      try {
        await waitOpen(sock);
        await this.session.drained();
        // Socket open only proves in-memory auth; require persisted creds before success.
        if (!readJson(this.session.creds)) throw new Error("the linked credentials were not found on disk");
        await this.opened(sock);
        void this.monitor(sock);
        return;
      } catch (err) {
        if (this.stopping) return;
        const status = statusOf(err);
        if ((status === RESTART_REQUIRED || status === TIMED_OUT) && !restarted.has(status)) {
          restarted.add(status);
          await this.close(sock);
        } else if (status === LOGGED_OUT && !restarted.has(LOGGED_OUT)) {
          restarted.add(LOGGED_OUT);
          await this.close(sock);
          rmSync(this.session.dir, { recursive: true, force: true });
        } else {
          if (status === LOGGED_OUT) emit({ type: "status", state: "logged_out" });
          console.error(`WhatsApp login failed: ${String(err)}`);
          process.exit(1);
        }
        sock = await this.socket(phone);
      }
    }
  }

  /** The monitor's close rules: 401 and 440 stop; others reconnect after backoff, up to 12 attempts. */
  private async monitor(first: WASocket): Promise<void> {
    let sock = first;
    let attempts = 0;
    for (;;) {
      const reason = await new Promise<unknown>((resolve) =>
        sock.ev.on("connection.update", (u) => u.connection === "close" && resolve(u.lastDisconnect?.error)),
      );
      if (this.stopping) return;
      this.sock = null;
      if (Date.now() - this.connectedAtMs > HEARTBEAT_MS) attempts = 0;
      const status = statusOf(reason);
      if (status === LOGGED_OUT) return this.end("logged_out");
      if (status === CONFLICT) return this.end("conflict");
      for (;;) {
        attempts += 1;
        if (attempts >= RECONNECT.maxAttempts) {
          console.error(`WhatsApp reconnect gave up after ${attempts} attempts: ${String(reason)}`);
          process.exit(1);
        }
        emit({ type: "status", state: "reconnecting" });
        await Bun.sleep(computeBackoff(attempts));
        if (this.stopping) return;
        sock = await this.socket();
        try {
          await waitOpen(sock, SOCKET_TIMING.connectTimeoutMs);
          await this.opened(sock);
          break;
        } catch (err) {
          await this.close(sock);
          const setup = statusOf(err);
          if (setup === LOGGED_OUT) return this.end("logged_out");
          if (setup === CONFLICT) return this.end("conflict");
        }
      }
    }
  }

  private async end(state: "logged_out" | "conflict"): Promise<never> {
    emit({ type: "status", state });
    await this.session.drained();
    process.exit(0);
  }

  private async close(sock: WASocket): Promise<void> {
    await sock.end(new Error("Taji WhatsApp socket close")).catch(() => sock.ws?.close?.());
    await this.session.drained();
  }

  send(to: string, text: string, imageB64?: string): Promise<void> {
    this.sends = this.sends.then(async () => {
      try {
        emit({ type: "sent", id: await this.sendOne(to, text, imageB64) });
      } catch (err) {
        const error = err instanceof Error ? err.message : String(err);
        emit(err instanceof Refused ? { type: "sent", error, refused: true } : { type: "sent", error });
      }
    });
    return this.sends;
  }

  private async sendOne(to: string, text: string, imageB64?: string): Promise<string> {
    const sock = this.sock;
    if (!sock) throw new Error("WhatsApp is not connected");
    const jid = toJid(to);
    if (!activeTimelock(this.timelock)) this.timelock = await sock.fetchAccountReachoutTimelock().catch(() => undefined);
    if (activeTimelock(this.timelock)) throw new Refused("WhatsApp reachout timelock is active; direct messages are temporarily blocked");
    const id = generateMessageIDV2(sock.user?.id);
    // Remembered before the send: Baileys upserts its own message before `sendMessage` resolves.
    this.outbound.remember(jid, id);
    if (imageB64) {
      const image = Buffer.from(imageB64, "base64");
      // An empty thumbnail keeps Baileys from looking for an image processor.
      await sock.sendMessage(
        jid,
        { image, caption: text || undefined, mimetype: "image/png", jpegThumbnail: "", ...pngSize(image) },
        { messageId: id },
      );
    } else {
      await sock.sendMessage(jid, { text }, { messageId: id });
    }
    return id;
  }

  /** Exits 1 with the session kept unless WhatsApp confirmed the removal: the phone may still list the device. */
  async logout(): Promise<void> {
    this.stopping = true;
    try {
      if (!this.sock) throw new Error("WhatsApp is not connected");
      await removeDevice(this.sock);
      await this.close(this.sock);
    } catch (err) {
      await this.session.drained();
      console.error(`WhatsApp logout failed: ${String(err)}`);
      process.exit(1);
    }
    await this.session.drained();
    rmSync(this.session.dir, { recursive: true, force: true });
    emit({ type: "status", state: "logged_out" });
    process.exit(0);
  }

  async quit(): Promise<void> {
    await this.sends;
    this.stopping = true;
    if (this.sock) await this.close(this.sock);
    await this.session.drained();
    process.exit(0);
  }
}

function main(): void {
  const dir = process.argv[2];
  if (!dir) {
    console.error("usage: taji-whatsapp <auth dir>");
    process.exit(2);
  }
  // stdout is the protocol: libsignal logs through console.
  for (const level of ["log", "info", "debug", "warn", "trace"] as const) {
    console[level] = (...args: unknown[]) => process.stderr.write(`${format(...args)}\n`);
  }
  const sidecar = new Sidecar(dir);
  const lines = createInterface({ input: process.stdin });
  lines.on("line", (line) => {
    let cmd: { cmd?: string; phone?: string; to?: string; text?: string; image_b64?: string };
    try {
      cmd = JSON.parse(line);
    } catch {
      console.error(`not a command: ${line}`);
      return;
    }
    if (cmd.cmd === "login") void sidecar.login(cmd.phone);
    else if (cmd.cmd === "send") void sidecar.send(cmd.to ?? "", cmd.text ?? "", cmd.image_b64);
    else if (cmd.cmd === "logout") void sidecar.logout();
    else if (cmd.cmd === "quit") void sidecar.quit();
    else console.error(`unknown command: ${line}`);
  });
  // The arm's end is ours.
  lines.on("close", () => void sidecar.quit());
}

if (import.meta.main) main();
