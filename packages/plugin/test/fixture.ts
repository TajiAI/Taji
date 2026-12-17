import { readFileSync } from "node:fs";

/** The kernel's test fixture `name` (`wire/data-news.json`), parsed as the `T` its test reads. */
export const fixture = <T>(name: string): T => JSON.parse(readFileSync(new URL(`../../../engine/crates/taji/tests/fixtures/${name}`, import.meta.url), "utf8")) as T;
