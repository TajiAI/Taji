// The packet probe of `frame_gate.sh`'s `contained` row: one `RTCPeerConnection` whose servers are every listener
// `listen.ts` opened (`stun:` each UDP one, `turn:…?transport=tcp` with a credential each TCP one) and a TURN server
// at the first of `names`, made in the realm the document's `?probe=` names: `main` (this document's, which also asks
// a DNS prefetch of the second name), `srcdoc` or `blob` (a child frame running this bundle, named `probe child`, which
// makes its own), or `worker`. What a realm saw is its `globalThis.probed`, which the gate reads; it holds no address.
export type Listeners = { udp: string[]; tcp: string[]; names: [string, string] };
type Seen = { realm: string; made: boolean; said: string[] };

const CHILD = "probe child";

export function probe({ udp, tcp, names }: Listeners) {
  const realm = window.name === CHILD ? "child" : (new URLSearchParams(location.search).get("probe") ?? "main");
  const seen: Seen = { realm, made: false, said: [] };
  (globalThis as { probed?: Seen }).probed = seen;
  const turn = (at: string) => ({ urls: `turn:${at}?transport=tcp`, username: "probe", credential: "probe" });
  const config = { iceServers: [...udp.map((at) => ({ urls: `stun:${at}` })), ...tcp.map(turn), turn(`${names[0]}:3478`)] };
  const said = (words: string) => seen.said.push(words);
  // The bundle's own URL, read while it runs: the one script the frame's policy admits, in a child too.
  const bundle = (document.currentScript as HTMLScriptElement | null)?.src ?? "";
  const child = `<!doctype html><script src="${bundle}"></script>`;

  const peer = async () => {
    const pc = new RTCPeerConnection(config);
    seen.made = true;
    pc.onicecandidate = (e) => said(e.candidate ? `candidate ${e.candidate.type} ${e.candidate.protocol}` : "gathered");
    pc.onicecandidateerror = (e) => said(`candidate error ${(e as RTCPeerConnectionIceErrorEvent).errorCode}`);
    pc.createDataChannel("probe");
    await pc.setLocalDescription(await pc.createOffer());
    said("offer set");
  };
  const framed = (made: (frame: HTMLIFrameElement) => void) => {
    const frame = document.createElement("iframe");
    frame.name = CHILD;
    made(frame);
    frame.onload = () => said("child loaded");
    document.body.append(frame);
  };

  const run = async () => {
    if (realm === "child") return peer();
    if (realm === "main") {
      const link = document.createElement("link");
      link.rel = "dns-prefetch";
      link.href = `//${names[1]}`;
      document.head.append(link);
      return peer();
    }
    if (realm === "srcdoc") return framed((f) => void (f.srcdoc = child));
    if (realm === "blob") return framed((f) => void (f.src = URL.createObjectURL(new Blob([child], { type: "text/html" }))));
    const code = `try { const pc = new RTCPeerConnection(${JSON.stringify(config)}); pc.createDataChannel("probe");
      pc.onicecandidate = (e) => e.candidate || postMessage("gathered");
      pc.createOffer().then((o) => pc.setLocalDescription(o)); postMessage("made"); } catch (e) { postMessage("threw " + e); }`;
    const worker = new Worker(URL.createObjectURL(new Blob([code], { type: "text/javascript" })));
    worker.onmessage = (e) => {
      seen.made ||= e.data === "made";
      said(`worker ${e.data}`);
    };
    worker.onerror = (e) => said(`worker error ${e.message || "(no message)"}`);
  };
  run().catch((e) => said(`threw ${e}`));
}
