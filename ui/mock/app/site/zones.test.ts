import { expect, test } from "bun:test";
import { SOURCE } from "./zones";

// `taji-script`'s `the_films_card_script_compiles` compiles zones.rs as the kernel compiles a custom.
test("the card's script is zones.rs, which the kernel's lane compiles", async () => {
  expect(SOURCE).toBe(await Bun.file(new URL("./zones.rs", import.meta.url)).text());
});
