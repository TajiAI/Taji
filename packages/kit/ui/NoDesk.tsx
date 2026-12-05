// The dead end of a kernel holding no desk, in the words every view says it with.
import ArtSlot from "../art/ArtSlot";

export default function NoDesk() {
  return (
    <div className="center ground" data-eid="state.nodesk">
      <ArtSlot drawing="desk" eid="state.nodesk.art" />
      <div className="t-state">No desk yet</div>
      <p>A desk holds one line of work: instructions, notes and documents. Ask your agent to make one.</p>
      <span className="code ink2">desks/new</span>
    </div>
  );
}
