"use client";

// Taji: the registry's attachment element (`@assistant-ui/attachment`) in Taji's parts: in the composer a chip (a 40px
// thumbnail, its name, a remove X) in the mentions' row; on a sent message a thumbnail opening it larger in a Taji glass
// dialog (`Float`), in place of the registry's avatar tile and shadcn dialog.
import { useEffect, useState, type FC } from "react";
import { XIcon } from "lucide-react";
import { Dialog } from "@base-ui/react/dialog";
import { AttachmentPrimitive, ComposerPrimitive, MessagePrimitive, useAuiState } from "@assistant-ui/react";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";

/** The attachment's image: its file as an object URL while it is in the composer, else its content's data URL. */
const useAttachmentSrc = () => {
  const file = useAuiState((s) => s.attachment.file);
  const content = useAuiState((s) => s.attachment.content?.find((part) => part.type === "image")?.image);
  const [url, setUrl] = useState<string>();
  useEffect(() => {
    if (!file) return setUrl(undefined);
    const made = URL.createObjectURL(file);
    setUrl(made);
    return () => URL.revokeObjectURL(made);
  }, [file]);
  return url ?? content;
};

const ComposerChip: FC = () => {
  const src = useAttachmentSrc();
  const name = useAuiState((s) => s.attachment.name);
  return (
    <AttachmentPrimitive.Root className="cp-attach-chip" data-eid="agent.attach.chip">
      {src && <img src={src} alt="" />}
      <span>{name}</span>
      <AttachmentPrimitive.Remove aria-label={`Remove ${name}`}>
        <XIcon size={12} strokeWidth={1.75} />
      </AttachmentPrimitive.Remove>
    </AttachmentPrimitive.Root>
  );
};

/** A sent image's thumbnail, opening it larger. */
export const SentImage: FC<{ src: string; name: string }> = ({ src, name }) => (
  <Dialog.Root>
    <Dialog.Trigger className="cp-attach-thumb" data-eid="agent.attach.thumb" aria-label={`Open ${name}`}>
      <img src={src} alt="" />
    </Dialog.Trigger>
    <Dialog.Portal>
      <Dialog.Backdrop className="scrim" />
      <Dialog.Popup className="cp-preview" data-eid="agent.attach.preview" render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
        <Dialog.Title className="cp-preview-t">{name}</Dialog.Title>
        <Close eid="agent.attach.preview.close" className="cp-preview-x" />
        <img src={src} alt={name} />
      </Dialog.Popup>
    </Dialog.Portal>
  </Dialog.Root>
);

const SentThumb: FC = () => {
  const src = useAttachmentSrc();
  const name = useAuiState((s) => s.attachment.name);
  if (!src) return null;
  return (
    <AttachmentPrimitive.Root className="cp-attach-sent">
      <SentImage src={src} name={name} />
    </AttachmentPrimitive.Root>
  );
};

export const UserMessageAttachments: FC = () => (
  <div className="cp-attach-row cp-attach-row--sent">
    <MessagePrimitive.Attachments>{() => <SentThumb />}</MessagePrimitive.Attachments>
  </div>
);

export const ComposerAttachments: FC = () => <ComposerPrimitive.Attachments>{() => <ComposerChip />}</ComposerPrimitive.Attachments>;
