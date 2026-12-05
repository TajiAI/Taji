import { describe, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { type BinaryNode, type WAMessage, WAMessageStubType } from "baileys";
import {
  APPEND_MAX_AGE_MS,
  Dedupe,
  type Event,
  OUTBOUND_TTL_MS,
  Outbound,
  RECONNECT,
  activeTimelock,
  chatOf,
  computeBackoff,
  inbound,
  isStaleAppend,
  messageKey,
  pairingRequester,
  pngSize,
  removeDevice,
  selfOf,
  toJid,
} from "./main";

const self = selfOf({ id: "15550001111:7@s.whatsapp.net", lid: "99887766:7@lid" })!;
const NOW = 1_800_000_000_000;

function msg(key: Partial<WAMessage["key"]>, text: string | null = "hello", extra: Partial<WAMessage> = {}): WAMessage {
  return {
    key: { id: "MSG1", remoteJid: self.pn, fromMe: true, ...key },
    message: text === null ? undefined : { conversation: text },
    messageTimestamp: NOW / 1000,
    ...extra,
  } as WAMessage;
}

function heard(type: string, m: WAMessage, outbound = new Outbound()) {
  return inbound(type, m, { self, outbound, now: NOW, connectedAtMs: NOW, synced: true });
}

describe("self", () => {
  test("strips the device and names the number", () => {
    expect(self).toEqual({ pn: "15550001111@s.whatsapp.net", lid: "99887766@lid", e164: "+15550001111" });
    expect(selfOf(undefined)).toBeNull();
  });

  test("the self-chat is its phone form whether Baileys names it by number or LID", () => {
    expect(chatOf({ remoteJid: "15550001111:3@s.whatsapp.net" }, self)).toBe(self.pn);
    expect(chatOf({ remoteJid: "99887766@lid" }, self)).toBe(self.pn);
    expect(chatOf({ remoteJid: "11112222@lid", remoteJidAlt: self.pn }, self)).toBe(self.pn);
    expect(chatOf({ remoteJid: "44443333@lid", remoteJidAlt: "15559990000@s.whatsapp.net" }, self)).toBe(
      "15559990000@s.whatsapp.net",
    );
  });
});

describe("inbound", () => {
  test("a self-chat text is heard as the owner's", () => {
    expect(heard("notify", msg({}))).toEqual({
      type: "message",
      id: "MSG1",
      chat: self.pn,
      sender: self.pn,
      fromMe: true,
      text: "hello",
      ts: NOW / 1000,
    });
  });

  test("a stranger's direct message keeps the stranger as sender", () => {
    const event = heard("notify", msg({ remoteJid: "15559990000@s.whatsapp.net", fromMe: false }));
    expect(event?.sender).toBe("15559990000@s.whatsapp.net");
    expect(event?.fromMe).toBe(false);
  });

  test("status, broadcast, group and newsletter chats are dropped", () => {
    for (const remoteJid of ["status@broadcast", "12345@broadcast", "120363000000@g.us", "120363000000@newsletter"]) {
      expect(heard("notify", msg({ remoteJid }))).toBeNull();
    }
  });

  test("only notify and append upserts are heard", () => {
    expect(heard("append", msg({}))).not.toBeNull();
    expect(heard("history", msg({}))).toBeNull();
  });

  test("a stale append is dropped, a fresh one heard", () => {
    const old = msg({}, "hi", { messageTimestamp: (NOW - APPEND_MAX_AGE_MS - 1000) / 1000 });
    expect(heard("append", old)).toBeNull();
    expect(heard("notify", old)).not.toBeNull();
  });

  test("a ciphertext placeholder and a textless message are dropped", () => {
    expect(heard("notify", msg({}, null, { messageStubType: WAMessageStubType.CIPHERTEXT }))).toBeNull();
    expect(heard("notify", msg({}, null))).toBeNull();
    expect(heard("notify", msg({}, "   "))).toBeNull();
  });

  test("extended and ephemeral texts are read", () => {
    const extended = msg({}, null, { message: { extendedTextMessage: { text: " linked " } } });
    expect(heard("notify", extended)?.text).toBe("linked");
    const ephemeral = msg({}, null, { message: { ephemeralMessage: { message: { conversation: "gone" } } } });
    expect(heard("notify", ephemeral)?.text).toBe("gone");
  });

  test("an echo of our own send is dropped, under its LID alias too", () => {
    const outbound = new Outbound();
    outbound.remember(toJid(self.pn), "MINE", NOW);
    expect(heard("append", msg({ id: "MINE" }), outbound)).toBeNull();
    expect(heard("append", msg({ id: "MINE", remoteJid: "99887766@lid", remoteJidAlt: self.pn }), outbound)).toBeNull();
    expect(heard("append", msg({ id: "OTHER" }), outbound)).not.toBeNull();
    // Only our own messages can be echoes.
    expect(heard("notify", msg({ id: "MINE", fromMe: false }), outbound)).not.toBeNull();
  });
});

describe("echo cache", () => {
  test("keys collapse devices and hosted domains", () => {
    expect(messageKey("15550001111:7@s.whatsapp.net", "A")).toBe("15550001111@s.whatsapp.net:A");
    expect(messageKey("15550001111:7@hosted", "A")).toBe("15550001111@s.whatsapp.net:A");
    expect(messageKey(self.pn, "unknown")).toBeNull();
    expect(messageKey(self.pn, " ")).toBeNull();
  });

  test("an id lives twenty minutes", () => {
    const outbound = new Outbound();
    outbound.remember(self.pn, "A", NOW);
    expect(outbound.isEcho(self.pn, "A", null, NOW + OUTBOUND_TTL_MS - 1)).toBe(true);
    expect(outbound.isEcho(self.pn, "A", null, NOW + OUTBOUND_TTL_MS)).toBe(false);
  });

  test("the oldest key goes past the size bound", () => {
    const cache = new Dedupe(60_000, 2);
    cache.check("a", NOW);
    cache.check("b", NOW);
    cache.check("c", NOW);
    expect([cache.peek("a", NOW), cache.peek("b", NOW), cache.peek("c", NOW)]).toEqual([false, true, true]);
  });
});

describe("rules", () => {
  test("backoff runs 2 s to 30 s", () => {
    expect(computeBackoff(1, () => 0)).toBe(RECONNECT.initialMs);
    expect(computeBackoff(2, () => 0)).toBe(3600);
    expect(computeBackoff(1, () => 1)).toBe(2500);
    expect(computeBackoff(20, () => 1)).toBe(RECONNECT.maxMs);
  });

  test("before history syncs, an append keeps a minute's grace before the connection", () => {
    const ctx = { now: NOW, connectedAtMs: NOW, synced: false };
    expect(isStaleAppend("append", (NOW - 59_000) / 1000, ctx)).toBe(false);
    expect(isStaleAppend("append", (NOW - 61_000) / 1000, ctx)).toBe(true);
    expect(isStaleAppend("append", undefined, ctx)).toBe(true);
  });

  test("a number becomes its user JID", () => {
    expect(toJid("+1 (555) 000-1111")).toBe("15550001111@s.whatsapp.net");
    expect(toJid(self.pn)).toBe(self.pn);
  });

  test("a timelock holds until it ends", () => {
    expect(activeTimelock({ isActive: true }, NOW)).toBe(true);
    expect(activeTimelock({ isActive: true, timeEnforcementEnds: new Date(NOW - 1) }, NOW)).toBe(false);
    expect(activeTimelock({ isActive: false }, NOW)).toBe(false);
    expect(activeTimelock(undefined, NOW)).toBe(false);
  });

  test("a PNG's size comes from its header", () => {
    const png = Buffer.alloc(24);
    png.write("IHDR", 12, "ascii");
    png.writeUInt32BE(390, 16);
    png.writeUInt32BE(844, 20);
    expect(pngSize(png)).toEqual({ width: 390, height: 844 });
    expect(pngSize(Buffer.from("not a png"))).toBeNull();
  });
});

describe("pairing code", () => {
  test("asks once on the first QR while unregistered and emits the code", async () => {
    const asked: string[] = [];
    const emitted: Event[] = [];
    const ask = pairingRequester(
      {
        authState: { creds: { registered: false } },
        requestPairingCode: async (phone) => {
          asked.push(phone);
          return "ABCD-1234";
        },
      },
      "+1 (555) 000-1111",
      (event) => emitted.push(event),
    );
    await ask();
    await ask();
    expect(asked).toEqual(["15550001111"]);
    expect(emitted).toEqual([{ type: "code", data: "ABCD-1234" }]);
  });

  test("stays silent without a phone number or when already registered", async () => {
    for (const [phone, registered] of [
      [undefined, false],
      ["---", false],
      ["15550001111", true],
    ] as const) {
      const asked: string[] = [];
      const emitted: Event[] = [];
      const ask = pairingRequester(
        {
          authState: { creds: { registered } },
          requestPairingCode: async (n) => {
            asked.push(n);
            return "ABCD-1234";
          },
        },
        phone,
        (event) => emitted.push(event),
      );
      await ask();
      expect(asked).toEqual([]);
      expect(emitted).toEqual([]);
    }
  });

  test("reports pairing code failures without throwing", async () => {
    const errors: unknown[] = [];
    const emitted: Event[] = [];
    const ask = pairingRequester(
      {
        authState: { creds: { registered: false } },
        requestPairingCode: async () => {
          throw new Error("rejected");
        },
      },
      "15550001111",
      (event) => emitted.push(event),
      (err) => errors.push(err),
    );
    await ask();
    expect(emitted).toEqual([]);
    expect(errors).toHaveLength(1);
  });
});

describe("unlink", () => {
  const me = "15550001111:7@s.whatsapp.net";
  function socket(reply: BinaryNode | undefined) {
    const sent: BinaryNode[] = [];
    return {
      sent,
      sock: {
        authState: { creds: { me: { id: me } } },
        query: async (node: BinaryNode) => {
          sent.push(node);
          return reply;
        },
      },
    };
  }

  test("sends Baileys' logout frame and resolves on WhatsApp's result", async () => {
    const { sent, sock } = socket({ tag: "iq", attrs: { type: "result" } });
    await removeDevice(sock);
    expect(sent).toEqual([
      {
        tag: "iq",
        attrs: { to: "@s.whatsapp.net", type: "set", xmlns: "md" },
        content: [{ tag: "remove-companion-device", attrs: { jid: me, reason: "user_initiated" } }],
      },
    ]);
  });

  test("an error reply or no reply rejects", async () => {
    const error = { tag: "iq", attrs: { type: "error" }, content: [{ tag: "error", attrs: { code: "401" } }] };
    await expect(removeDevice(socket(error).sock)).rejects.toThrow();
    await expect(removeDevice(socket(undefined).sock)).rejects.toThrow();
  });
});

test("a send before login is answered, and quit exits", async () => {
  const dir = mkdtempSync(join(tmpdir(), "taji-whatsapp-"));
  const child = Bun.spawn(["bun", join(import.meta.dir, "main.ts"), join(dir, "auth")], {
    stdin: "pipe",
    stdout: "pipe",
    stderr: "inherit",
  });
  child.stdin.write(`${JSON.stringify({ cmd: "send", to: self.pn, text: "hi" })}\n`);
  child.stdin.write(`${JSON.stringify({ cmd: "quit" })}\n`);
  child.stdin.end();
  expect(await child.exited).toBe(0);
  expect((await new Response(child.stdout).text()).trim()).toBe(
    JSON.stringify({ type: "sent", error: "WhatsApp is not connected" }),
  );
});
