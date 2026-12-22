// What stands under the Plugins sheet's head: a tool's detail, a search's results, Discover or Yours. A module of its own,
// loaded late, since it holds Connections' rows.
import { useEffect } from "react";
import { useConnectedApp } from "../../connections/apps";
import Detail from "./Detail";
import Discover, { Results } from "./Discover";
import { held, rowTool, type Tool } from "./model";
import { useReads } from "./reads";
import { go, useShown } from "./store";
import Yours from "./Yours";

export default function Body() {
  const { tab, category, query, searching, picked } = useShown();
  const reads = useReads();
  const connected = useConnectedApp();
  const all: Tool[] = picked === null ? [] : [...reads.tools, ...held(reads.plugins ?? []).map((row) => rowTool(row, reads.lineOf(row)))];
  // An offer installed since it was opened is its row.
  const tool = all.find((one) => one.key === picked) ?? all.find((one) => one.key === picked?.replace("offer:", "row:"));
  const gone = picked !== null && !tool && reads.plugins !== undefined;
  useEffect(() => {
    if (gone) go({ picked: null });
  }, [gone]);
  if (tool) return <Detail tool={tool} reads={reads} />;
  if (searching) return <Results reads={reads} query={query} connected={connected} />;
  return tab === "yours" ? <Yours reads={reads} /> : <Discover reads={reads} category={category} />;
}
