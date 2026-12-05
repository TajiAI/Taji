// The host's services in the window's realm: the shell's symbol search and note (`bindShell`), and the book's pick.
// A frame's half is `frame/host.test.ts`'s.
import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import type { AccountRow } from "../state/account";
import { pickSymbol, say, usePickedAccount } from "./host";
import { bindShell } from "./shell";

test("pickSymbol answers what the shell's search picked, and null with no shell bound", async () => {
  const unbind = bindShell({ pickSymbol: async () => "equity:AAPL" });
  expect(await pickSymbol()).toBe("equity:AAPL");
  unbind();
  expect(await pickSymbol()).toBeNull();
});

test("say hands the shell's note one line of at most 200 characters, and nothing with no shell bound", () => {
  const said: string[] = [];
  const unbind = bindShell({ say: (note) => void said.push(note) });
  say("saved");
  say(`a\r\nb ${"x".repeat(300)}`);
  unbind();
  say("unheard");
  expect(said).toEqual(["saved", `a b ${"x".repeat(196)}`]);
});

function Shown() {
  const pick = usePickedAccount();
  return <>{pick ? `${pick.id} ${pick.alias} ${pick.live}` : "none"}</>;
}

const row = (id: string, alias: string, live: boolean) => ({ id, alias, brokerage: "venue", live, bound: true, classes: ["equity"] }) as AccountRow;

test("usePickedAccount is the book picker's row as id, alias and live, null with none bound in the stage", () => {
  const shown = (accounts: AccountRow[]) => {
    const client = new QueryClient();
    client.setQueryData(["read", "link"], { accounts });
    client.setQueryData(["read", "ui"], { stage: "paper" });
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Shown />
      </QueryClientProvider>,
    );
  };
  expect(shown([row("venue_paper_1", "Paper", false), row("venue_live_2", "Live", true)])).toBe("venue_paper_1 Paper false");
  expect(shown([row("venue_live_2", "Live", true)])).toBe("none");
});
