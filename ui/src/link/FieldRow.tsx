// A form's field row and its refusal, shared by the sheet's forms (`ui/src/sheet/Link.tsx`) and the page's own
// (`Sheet.tsx`): neither realm imports the other's.
import { cloneElement, isValidElement, useId, type ReactNode } from "react";
import { Field } from "@taji/kit/liquikit/field";
import Said, { type SaidValue } from "@taji/kit/ui/Said";

export type Phase = "idle" | "posting" | "done" | "refused";

/** `note` is guidance under the box, where `error` is a refusal beside the label. */
export function FieldRow({
  label,
  error,
  note,
  invalid,
  children,
}: {
  label: string;
  error: ReactNode;
  note?: string;
  invalid?: boolean;
  children: ReactNode;
}) {
  const errorId = useId();
  const described = invalid && error !== null && error !== undefined ? errorId : undefined;
  const child =
    described && isValidElement<{ "aria-describedby"?: string }>(children)
      ? cloneElement(children, {
          "aria-describedby": [children.props["aria-describedby"], described].filter(Boolean).join(" "),
        })
      : children;
  return (
    <Field.Root className="ls-field" invalid={invalid}>
      <span className="ls-lab">
        <Field.Label>{label}</Field.Label>
        {error !== null && error !== undefined && <span id={errorId}>{error}</span>}
      </span>
      {child}
      {note && <Field.Description className="ls-note">{note}</Field.Description>}
    </Field.Root>
  );
}

export function Refusal({ phase, said }: { phase: Phase; said: SaidValue | null }) {
  return <Said className="ls-err" data-eid="link.sheet.error" said={phase === "refused" ? said : null} />;
}
