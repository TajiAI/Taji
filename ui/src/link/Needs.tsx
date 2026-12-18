// A no_data pane's Link provider: the providers the kernel says would serve its read (`would` on the layout's pane row),
// each by its mark and its link form's title; picking one opens its link sheet.
import { Menu } from "@base-ui/react/menu";
import { useMarks } from "@taji/kit/book/AccountFace";
import { named } from "@taji/kit/link/forms";
import Act from "@taji/kit/ui/Act";
import { MenuPop } from "@taji/kit/ui/Pop";
import { useNode } from "@taji/plugin";
import type { FormsNode } from "./forms";
import { openLink } from "./Sheet";
import "./needs.css";

// A provider's mark, its link form's title and "Needs a key" where its form has a secret: the menu's row and the pane's button.
function Face({ id }: { id: string }) {
  const forms = useNode<FormsNode>("link/forms").data?.forms ?? [];
  const form = forms.find((one) => one.plugin === id);
  const mark = useMarks()(id);
  return (
    <>
      {mark ? <img className="needs-mark" src={mark.src} alt="" /> : <i className="needs-mark" />}
      <span className="needs-name">{form?.title ?? named(id)}</span>
      {form?.fields.some((one) => one.kind === "secret") && <span className="needs-key">Needs a key</span>}
    </>
  );
}

const open = (id: string, forms: FormsNode["forms"]) => openLink(forms.find((one) => one.plugin === id)?.form ?? id);

/** A no_data pane's fill: its sentence, then each provider that would serve it as a button opening its link sheet. */
export function Providers({ would, sentence }: { would?: string[]; sentence: string }) {
  const forms = useNode<FormsNode>("link/forms").data?.forms ?? [];
  return (
    <>
      <span>{sentence}</span>
      {!!would?.length && (
        <span className="needs-buttons">
          {would.map((id) => (
            <Act key={id} className="needs-provider" eid={`pane.state.provider.${id}`} onClick={() => open(id, forms)}>
              <Face id={id} />
            </Act>
          ))}
        </span>
      )}
    </>
  );
}

export default function Needs({ would, sentence }: { would: string[]; sentence: string }) {
  const forms = useNode<FormsNode>("link/forms").data?.forms ?? [];
  return (
    <Menu.Root>
      <Menu.Trigger render={<Act className="needs-link" eid="pane.needs.link" />}>Link provider</Menu.Trigger>
      <MenuPop className="needs-picker" data-eid="pane.needs.picker" aria-label={sentence}>
        {would.map((id) => (
          <Menu.Item key={id} className="needs-provider" data-eid={`pane.needs.provider.${id}`} onClick={() => open(id, forms)}>
            <Face id={id} />
          </Menu.Item>
        ))}
        <p className="needs-foot">Anything else with an API: your agent writes the source.</p>
      </MenuPop>
    </Menu.Root>
  );
}
