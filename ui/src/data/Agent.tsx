import { useScrollRegion } from "@taji/kit/ui/scrollRegion";

type Read = { call: string; body: unknown };

function Call({ read }: { read: Read }) {
  const scrolls = useScrollRegion<HTMLPreElement>(read.call);
  return (
    <div className="call" data-eid="data.agent.read">
      <div className="cl">{read.call}</div>
      <pre {...scrolls}>{read.body === undefined ? "reading…" : JSON.stringify(read.body, null, 2)}</pre>
    </div>
  );
}

// The agent lens: the nodes the page draws, printed as the agent reads them.
export default function Agent({ reads, onClose }: { reads: Read[]; onClose: () => void }) {
  const scrolls = useScrollRegion<HTMLDivElement>("As your agent reads it");
  return (
    <aside className="agent-lens" data-eid="data.agent">
      <div className="ah">
        <b>As your agent reads it</b>
        <span>the nodes the page draws</span>
        {/* The drawer covers the header's lens button, so it closes itself. */}
        <button type="button" className="close" onClick={onClose} data-eid="data.agent.close">
          Close
        </button>
      </div>
      <div className="body" {...scrolls}>
        {reads.map((read) => (
          <Call key={read.call} read={read} />
        ))}
      </div>
    </aside>
  );
}
