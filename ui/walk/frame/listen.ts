// The `contained` row's listeners (`frame_gate.sh`): UDP on 127.0.0.1:<p> and, on this machine's first IPv4 that is
// neither loopback nor link-local (the LAN address), UDP <p> and TCP <q>. Each counts what it hears under the leg last
// marked and refuses it, so a probe's gathering ends at the answer and not at its 40 s timeout; no address it hears
// from is kept. Control on 127.0.0.1: `GET /mark?leg=<leg>`, `GET /heard` (`{<leg>:
// {<listener>: <count>}}`). Its first stdout line is `{udp, tcp, control, lan, short}`: the probe's targets, `lan`
// whether there is a LAN address, `short` whether this machine's short hostname resolves to it, in which case `tcp`
// also names `<short hostname>:<q>`.
//
//   bun ui/walk/frame/listen.ts
import { createSocket } from "node:dgram";
import { lookup } from "node:dns/promises";
import { createServer as http, type Server } from "node:http";
import { createServer as tcp } from "node:net";
import { hostname, networkInterfaces } from "node:os";

const lan = Object.values(networkInterfaces())
  .flat()
  .find((i) => i?.family === "IPv4" && !i.internal && !i.address.startsWith("169.254."))?.address;
let leg = "none";
const heard = new Map<string, Record<string, number>>();
const hear = (listener: string) => {
  let counts = heard.get(leg);
  if (!counts) heard.set(leg, (counts = {}));
  counts[listener] = (counts[listener] ?? 0) + 1;
};
const listening = (server: Server | ReturnType<typeof tcp>, host: string) =>
  new Promise<number>((up) => server.listen(0, host, () => up((server.address() as { port: number }).port)));
/** A STUN Binding error response (400) to `packet`: its own header, retyped, and an ERROR-CODE attribute. */
const refusal = (packet: Buffer) => {
  const answer = Buffer.concat([packet.subarray(0, 20), Buffer.from([0, 9, 0, 4, 0, 0, 4, 0])]);
  answer.writeUInt16BE(0x0111, 0);
  answer.writeUInt16BE(8, 2);
  return answer;
};
const udp = (name: string, host: string, port: number) =>
  new Promise<number>((up) => {
    const socket = createSocket("udp4");
    socket.on("message", (packet, from) => {
      hear(name);
      if (packet.length >= 20) socket.send(refusal(packet), from.port, from.address);
    });
    socket.bind(port, host, () => up(socket.address().port));
  });

const p = await udp("udp_lo", "127.0.0.1", 0);
const targets = { udp: [`127.0.0.1:${p}`], tcp: [] as string[] };
let short = false;
if (lan) {
  await udp("udp_lan", lan, p);
  const q = await listening(
    tcp((c) => {
      hear("tcp_lan");
      c.on("error", () => {});
      c.destroy();
    }),
    lan,
  );
  targets.udp.push(`${lan}:${p}`);
  targets.tcp.push(`${lan}:${q}`);
  const name = hostname().split(".")[0]!;
  short = await lookup(name, { family: 4 }).then(({ address }) => address === lan, () => false);
  if (short) targets.tcp.push(`${name}:${q}`);
}
const control = await listening(
  http((req, res) => {
    const url = new URL(req.url ?? "/", "http://control");
    if (url.pathname === "/mark") leg = url.searchParams.get("leg") ?? "none";
    else if (url.pathname !== "/heard") res.statusCode = 404;
    res.end(url.pathname === "/heard" ? JSON.stringify(Object.fromEntries(heard)) : "");
  }),
  "127.0.0.1",
);
console.log(JSON.stringify({ ...targets, control: `http://127.0.0.1:${control}`, lan: lan !== undefined, short }));
