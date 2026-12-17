import { expect, test } from "bun:test";
import { Dialog } from "@base-ui/react/dialog";
import { renderToStaticMarkup } from "react-dom/server";
import { Head } from "./Sheet";

test("a dialog's title carries its words as a tip shown only while its ellipsis cuts them, under it", () => {
  const title = "Relative Strength Index with Bollinger Bands on a smoothed source";
  const html = renderToStaticMarkup(
    <Dialog.Root open>
      <Head title={title} />
    </Dialog.Root>,
  );
  const head = html.match(/<h2[^>]*>/)![0];
  expect(head).toContain('class="dlg-t"');
  expect(head).toContain(`data-tip="${title}"`);
  expect(head).toContain("data-tip-cut");
  expect(head).toContain('data-tip-side="bottom"');
});
