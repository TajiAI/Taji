import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { mockModule } from "@taji/kit/test/mockModule";

// A server render draws no portal: the dialog's parts stand in as plain elements, carrying what the page gives them.
type Part = { children?: ReactNode; className?: string; [prop: string]: unknown };
await mockModule("@base-ui/react/dialog", () => ({
  Dialog: {
    Root: ({ children }: Part) => <>{children}</>,
    Portal: ({ children }: Part) => <>{children}</>,
    Popup: ({ children, className, initialFocus: _, finalFocus: __, ...rest }: Part) => (
      <div className={className} {...rest}>
        {children}
      </div>
    ),
    Title: ({ children, className }: Part) => <h2 className={className}>{children}</h2>,
    Close: ({ children, render: _, ...rest }: Part) => <button {...rest}>{children}</button>,
  },
}));
const { Consent, List, SAID, Said } = await import("./Install");
type Offer = import("./Install").Offer;

// The kernel's lines for `plugins/echo` with a SKILL.md (`install::lines`), as the install gate packs it.
const SKILL = "Instructs your agent, in the taji skill (SKILL.md):\n---\nname: echo\ndescription: How to use echo.\n---\n\nEcho says back.\n";
const ECHO: Offer = {
  id: "echo",
  name: "Echo",
  version: "0.1.0",
  publisher: "Gate",
  panes: [],
  lines: [
    "Echo (echo) 0.1.0, published by Gate.",
    "Places no order through Taji: orders reach your accounts only by Taji's own order path, which an installed plugin cannot call.",
    "Runs its own program, echo, confined to its own folder.",
    "Has no network access.",
    "Adds the verb echo/say, your agent's tool echo_say for local, page, agent; it says: “Says the text back.”.",
    SKILL,
  ],
  added: [],
  digest: "d1",
  refused: null,
  installed: null,
};
const UPDATE: Offer = {
  ...ECHO,
  version: "0.2.0",
  lines: ["Updates Echo from 0.1.0 to 0.2.0.", ...ECHO.lines.slice(0, 3).map((line) => line.replace("0.1.0", "0.2.0")), "Connects to api.echo.example.", ECHO.lines[4]!, SKILL],
  added: ["Updates Echo from 0.1.0 to 0.2.0.", "Echo (echo) 0.2.0, published by Gate.", "Connects to api.echo.example."],
  digest: "d2",
  installed: { version: "0.1.0", publisher: "Gate", enabled: true },
};
const BARE: Offer = { ...ECHO, lines: ECHO.lines.slice(0, 4), digest: "d3" };

/** The markup, its entities read back as the text they stand for. */
const drawn = (node: ReactNode, client = new QueryClient()) =>
  renderToStaticMarkup(<QueryClientProvider client={client}>{node}</QueryClientProvider>)
    .replace(/&quot;/g, '"')
    .replace(/&#x27;/g, "'")
    .replace(/&amp;/g, "&");
const consent = (offer: Offer, answered: { status: number; body: unknown } | null = null) => drawn(<Consent offered={offer} onBack={() => {}} onLink={() => {}} answered={answered} />);
const armed = (markup: string) => /data-armed="(\w+)"/.exec(markup)?.[1];
/** Each line drawn, its text and its box's text joined as the kernel sent them. */
const lines = (markup: string) => [...markup.matchAll(/<li data-eid="plugins\.line">(.*?)<\/li>/gs)].map(([, inner]) => inner!.replace(/<pre[^>]*>/, "\n").replace(/<\/pre>/, ""));

test("the consent page draws the name, version and publisher, then every line verbatim, a text in its box", () => {
  const markup = consent(ECHO);
  expect(markup).toContain(">Echo</h2>");
  expect(markup).toContain("0.1.0 · published by Gate");
  expect(lines(markup)).toEqual(ECHO.lines);
  expect(markup).toContain('<pre class="in-text" tabindex="0" data-eid="plugins.text">');
});

test("Install is disarmed until every text is scrolled to its end; with none it is armed", () => {
  // A server render runs no layout effect: a box is unread as drawn.
  expect(armed(consent(ECHO))).toBe("false");
  expect(consent(ECHO)).toContain('data-eid="plugins.unread"');
  expect(armed(consent(BARE))).toBe("true");
});

test("an update draws its added lines first, then what was already agreed to", () => {
  const markup = consent(UPDATE);
  expect(markup).toContain("Update a plugin");
  const shown = lines(markup);
  expect(shown.slice(0, UPDATE.added.length)).toEqual(UPDATE.added);
  expect(shown.slice(UPDATE.added.length)).toEqual(UPDATE.lines.filter((line) => !UPDATE.added.includes(line)));
  expect(markup.indexOf("New in this offer")).toBeLessThan(markup.indexOf("Already agreed to"));
});

test("a 409 consent redraws the lines it answers and disarms Install until they are read again", () => {
  const redrawn = [...BARE.lines, "Connects to api.echo.example.", SKILL];
  const reason = "This plugin's permissions changed since you read them. Read them again to install.";
  const markup = consent(BARE, { status: 409, body: { error: "consent", reason, lines: redrawn, digest: "d4" } });
  expect(lines(markup)).toEqual(redrawn);
  expect(markup).toContain("Its permissions changed");
  expect(markup).toContain(SAID.consent!);
  expect(markup).toContain(reason);
  expect(armed(markup)).toBe("false");
});

test("an offer the kernel refuses draws its reason with Install disabled", () => {
  const markup = consent({ ...BARE, refused: { error: "unsupported", reason: "outsider: a data source installs once the hub follows the registry" } });
  expect(markup).toContain('data-error="unsupported"');
  expect(markup).toContain("Outsider: a data source installs once the hub follows the registry");
  expect(armed(markup)).toBe("false");
  expect(markup).not.toContain('data-eid="plugins.unread"');
});

test("each refusal the sheet draws says its title and the kernel's sentence", () => {
  const words = ["no_registry", "signature", "registry", "not_found", "consent", "claim", "manifest", "unsupported", "artifact", "start", "not_installed", "installed"];
  expect(Object.keys(SAID).sort()).toEqual([...words].sort());
  for (const error of words) {
    const markup = drawn(<Said answer={{ status: 409, body: { error, reason: `why ${error}` } }} />);
    expect(markup).toContain(`data-error="${error}"`);
    expect(markup).toContain(SAID[error]!);
    expect(markup).toContain(`Why ${error}`);
  }
  // An install's refusal draws on the consent page, over its lines.
  const refused = consent(BARE, { status: 502, body: { error: "start", reason: "echo exited before its hello" } });
  expect(refused).toContain('data-error="start"');
  expect(lines(refused)).toEqual(BARE.lines);
});

test("the list draws each installed row with its update, then the offers; a refused index read draws its refusal", () => {
  const row = { id: "echo", version: "0.1.0", source: "installed" as const, publisher: "Gate", enabled: true, reason: null };
  const other: Offer = { ...BARE, id: "weather", name: "Weather", digest: "d5" };
  const markup = drawn(<List rows={[row]} offers={[{ ...ECHO, installed: UPDATE.installed }, UPDATE, other]} refused={null} onOffer={() => {}} onShipped={() => {}} onUninstall={() => {}} onLink={() => {}} onLive={() => {}} />);
  expect(markup).toContain('data-eid="plugins.row.echo"');
  expect(markup).toContain("Update to 0.2.0…");
  expect(markup).toContain('data-eid="plugins.offer.weather"');
  expect(markup).not.toContain('data-eid="plugins.offer.echo"');
  // Updated to the registry's newest, the older offer it left is no update.
  const updated = { ...row, version: "0.2.0" };
  const held = { version: "0.2.0", publisher: "Gate", enabled: true };
  expect(drawn(<List rows={[updated]} offers={[{ ...ECHO, installed: held }, { ...UPDATE, installed: held }]} refused={null} onOffer={() => {}} onShipped={() => {}} onUninstall={() => {}} onLink={() => {}} onLive={() => {}} />)).not.toContain(
    'data-eid="plugins.row.echo.update"',
  );
  const unread = drawn(<List rows={[]} offers={[]} refused={{ status: 503, body: { error: "no_registry", reason: "the setting taji.plugins.registry names no registry" } }} onOffer={() => {}} onShipped={() => {}} onUninstall={() => {}} onLink={() => {}} onLive={() => {}} />);
  expect(unread).toContain('data-error="no_registry"');
  expect(unread).toContain("The setting taji.plugins.registry names no registry");
});

test("a plugin the agent wrote is listed apart under Yours, its seated <id>@N and state, its switch and no Uninstall or update", () => {
  const installed = { id: "echo", version: "0.1.0", source: "installed" as const, publisher: "Gate", enabled: true, reason: null };
  const written = { id: "levels", version: "0.0.1", source: "written" as const, enabled: false, reason: "disabled", written: { head: 3, seated: 2, follow: false, hosts: ["a.example.com"], added: [] } };
  const markup = drawn(<List rows={[written, installed]} offers={[{ ...ECHO, id: "levels" }]} refused={null} onOffer={() => {}} onShipped={() => {}} onUninstall={() => {}} onLink={() => {}} onLive={() => {}} />);
  const yours = markup.indexOf(">Yours</div>");
  expect(yours).toBeGreaterThan(markup.indexOf('data-eid="plugins.row.echo"'));
  expect(markup.indexOf('data-eid="plugins.row.levels"')).toBeGreaterThan(yours);
  expect(markup).toContain(">levels@2 · Off</div>");
  expect(markup).toMatch(/data-eid="plugins\.row\.levels\.turn"[^>]*>.*?Turn on</s);
  expect(markup).not.toContain("plugins.row.levels.uninstall");
  expect(markup).not.toContain("plugins.row.levels.update");
});

test("an unsupported offer disables Install and carries the kernel's reason on data-tip", () => {
  const outsider: Offer = { ...BARE, id: "outsider", name: "Outsider", refused: { error: "unsupported", reason: "outsider: a data source installs once the hub follows the registry" } };
  const markup = drawn(<List rows={[]} offers={[outsider]} refused={null} onOffer={() => {}} onShipped={() => {}} onUninstall={() => {}} onLink={() => {}} onLive={() => {}} />);
  expect(markup).toContain('data-eid="plugins.offer.outsider.open"');
  expect(markup).toContain('disabled=""');
  expect(markup).toContain('data-tip="Outsider: a data source installs once the hub follows the registry"');
});

const depth = (providers: string[]) => [{ product: "depth", span: "live", providers }];
const NEEDS = "Needs order book on equities: link Schwab or turn on Interactive Brokers";
/** The reads Link needs: Schwab's form, and IBKR linked with its data off. */
const linkable = () => {
  const client = new QueryClient();
  client.setQueryData(["read", "link/forms"], { forms: [{ plugin: "schwab", form: "schwab" }, { plugin: "ibkr", form: "ibkr-paper" }] });
  client.setQueryData(["read", "link"], { data: { ibkr: { enabled: false } } });
  return client;
};

test("an installed row says its readiness in one line: ready, or its first need with Link; a plugin off says none", () => {
  const held = { version: "0.1.0", source: "installed" as const, publisher: "Taji", reason: null };
  const flow = { ...held, id: "flow", enabled: true, layers: [{ label: "Liquidity", readiness: [{ class: "equity", sentence: NEEDS, short: "", missing: depth(["schwab", "ibkr"]) }, { class: "crypto", sentence: "Ready: order book from Alpaca", short: "", missing: [] }] }, { label: "Prints", readiness: [{ class: "equity", sentence: "Ready: trades from Alpaca", short: "", missing: [] }] }] };
  const pool = { ...held, id: "pool", enabled: true, layers: [{ label: "Levels", readiness: [{ class: "equity", sentence: "Ready: trades from Alpaca", short: "", missing: [] }, { class: "future", sentence: "Ready: trades from Yahoo Finance", short: "", missing: [] }] }] };
  const off = { ...pool, id: "off", enabled: false, reason: "disabled" };
  const markup = drawn(<List rows={[flow, pool, off]} offers={[]} refused={null} onOffer={() => {}} onShipped={() => {}} onUninstall={() => {}} onLink={() => {}} onLive={() => {}} />, linkable());
  expect(markup).toContain(`data-eid="plugins.row.flow.ready" data-ready="link">${NEEDS}</div>`);
  expect(markup).toContain('data-eid="plugins.row.flow.link"');
  expect(markup).toContain('data-eid="plugins.row.pool.ready" data-ready="ready">Ready: trades from Alpaca; Ready: trades from Yahoo Finance</div>');
  expect(markup).not.toContain("plugins.row.pool.link");
  expect(markup).not.toContain("plugins.row.off.ready");
});

test("the consent page lists what it needs, a line per class, before the kernel's lines; Link only where a form readies it", () => {
  const offer: Offer = { ...BARE, layers: [{ label: "Liquidity", readiness: [{ class: "equity", sentence: "Needs order book on equities: link Schwab", short: "", missing: depth(["schwab"]) }, { class: "future", sentence: "Needs order book on futures: turn on Interactive Brokers", short: "", missing: depth(["ibkr"]) }, { class: "crypto", sentence: "Ready: order book from Alpaca", short: "", missing: [] }] }] };
  const markup = drawn(<Consent offered={offer} onBack={() => {}} onLink={() => {}} />, linkable());
  const rows = [...markup.matchAll(/<li data-eid="plugins\.needs\.(\w+)" data-ready="(\w+)">(.*?)<\/li>/gs)].map(([, cls, state, inner]) => [cls, state, inner!.replace(/<[^>]+>/g, "|")]);
  expect(rows.map(([cls, state]) => [cls, state])).toEqual([
    ["equity", "link"],
    ["future", "link"],
    ["crypto", "ready"],
  ]);
  expect(rows[0]![2]).toContain("|Equities||Needs order book on equities: link Schwab|");
  expect(markup).toContain('data-eid="plugins.needs.equity.link"');
  // IBKR is linked and off: no form readies it here.
  expect(markup).not.toContain("plugins.needs.future.link");
  expect(markup.indexOf("What it needs")).toBeLessThan(markup.indexOf('data-eid="plugins.line"'));
  expect(consent(BARE)).not.toContain("What it needs");
});
