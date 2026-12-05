// The kernel's wire fixtures (`engine/crates/taji/tests/fixtures/wire/`) as a test reads them.
/** A column as the wire fixture names it: `[name, Arrow type as arrow-rs prints it, nullable]`, the kernel's own schema. */
export type Column = [string, string, boolean];

/** A rows fixture as the kernel wrote it: its table printed, and its schema. */
export type Fixture = { pretty: string; schema: unknown[] };

/** The wire fixture's own rows, read off its printed table: each cell's text, a blank one absent, a list `[A, B]` its items. */
export function fixtureRows(fixture: Fixture): Record<string, unknown>[] {
  const columns = fixture.schema as Column[];
  const lines = fixture.pretty.split("\n").filter((line) => line.startsWith("|")).slice(1);
  return lines.map((line) => {
    const cells = line.slice(1, -1).split(" | ").map((cell) => cell.trim());
    return Object.fromEntries(
      columns.flatMap(([name, type], i): [string, unknown][] => {
        const cell = cells[i]!;
        if (cell === "") return [];
        if (type === "List(Utf8)") return [[name, cell === "[]" ? [] : cell.slice(1, -1).split(", ")]];
        return [[name, type === "Boolean" ? cell === "true" : cell]];
      }),
    );
  });
}
