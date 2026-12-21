// An answer's markdown as it streams: cut into blocks that draw as the whole does, only the last of them parsed again.
import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");
/** The text of each parse: every one runs its remark plugins. */
let parsed: string[] = [];
const { default: gfm } = await import("remark-gfm");
mock.module("remark-gfm", () => ({
  default(this: ThisParameterType<typeof gfm>) {
    gfm.call(this);
    return (_tree: unknown, file: { value: unknown }) => void parsed.push(String(file.value));
  },
}));
const { act, useState } = await import("react");
const { TextMessagePartProvider } = await import("@assistant-ui/react");
const { blocksOf, MarkdownText } = await import("./markdown-text");

const ANSWER = `# SPY

Support is **at 512**, the third test.

- one

- two
  - nested

  still two

1. first

2. second

\`\`\`ts
const a = 1;

const b = 2;
\`\`\`

- a fence in a list

  \`\`\`
  held

  open
  \`\`\`

> quoted

| Level | Hits |
| --- | --- |
| 512 | 3 |

    indented code

    more of it

Done.`;

/** A part whose text the test moves, drawn as it streams. */
async function streaming(first: string) {
  let say!: (text: string) => void;
  const Part = () => {
    const [text, setText] = useState(first);
    say = setText;
    return (
      <TextMessagePartProvider text={text} isRunning>
        <MarkdownText />
      </TextMessagePartProvider>
    );
  };
  const mount = await mountIn(<Part />);
  await until(() => true);
  return {
    mount,
    say: async (text: string) => {
      await act(async () => say(text));
      await until(() => true);
    },
  };
}
/** Its markup less the newlines the parser leaves between blocks and the ids each mount makes. */
const drawn = (mount: HTMLElement) => mount.querySelector(".tw\\:aui-md")!.innerHTML.replace(/>\n+</g, "><").replace(/ id="[^"]*"/g, "").trim();

test("a token parses the last block of a streaming answer, not the answer", async () => {
  const before = Array.from({ length: 40 }, (_, n) => `Paragraph ${n} about the tape.`).join("\n\n");
  const at = await streaming(`${before}\n\nThe last`);
  parsed = [];
  await at.say(`${before}\n\nThe last one`);
  expect(at.mount.textContent).toContain("The last one");
  expect(new Set(parsed)).toEqual(new Set(["The last one"]));
});

test("a streamed answer draws as the same answer drawn whole, at every length", async () => {
  const at = await streaming("");
  for (let end = 0; end <= ANSWER.length; end += 23) await at.say(ANSWER.slice(0, end));
  await at.say(ANSWER);
  const whole = await mountIn(
    <TextMessagePartProvider text={ANSWER}>
      <MarkdownText />
    </TextMessagePartProvider>,
  );
  await until(() => true);
  expect(drawn(at.mount)).toBe(drawn(whole));
  expect(drawn(whole)).toContain("<table");
});

test("blocks cut at a blank line outside a fence and a list, and hold every character", () => {
  expect(blocksOf(ANSWER).map((block) => block.split("\n")[0])).toEqual(["# SPY", "Support is **at 512**, the third test.", "- one", "```ts", "- a fence in a list", "> quoted", "| Level | Hits |", "Done."]);
  expect(blocksOf(ANSWER).join("\n")).toBe(ANSWER);
  expect(blocksOf("")).toEqual([""]);
  expect(blocksOf("~~~\na\n\nb")).toEqual(["~~~\na\n\nb"]);
});

test("a definition or HTML, which reaches over blocks, leaves the answer one block", () => {
  for (const text of ["See [the note][1].\n\n[1]: https://example.com", "Held[^1]\n\n[^1]: Twice.", "<!-- a\n\nb -->\n\nc"]) expect(blocksOf(text)).toEqual([text]);
});
