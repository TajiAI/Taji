// The window's toasts as Base UI's `Toast` on `Float`: a toast fades in within `--dur-2` and leaves in one frame, as every
// pop-out does (`Pop.tsx`). Each sits `GAP` under the toasts above it. A toast's `data.eid` names its root and (`.dismiss`) its ✕
// for the walks and shots; its words opt out of swipe-to-dismiss so a drag selects them.
import { Toast } from "@base-ui/react/toast";
import { X } from "lucide-react";
import type { CSSProperties } from "react";
import Float from "./Float";
import "./toast.css";

const GAP = 8;

export default function ToastStack({ container }: { container: HTMLElement }) {
  const { toasts } = Toast.useToastManager();
  let below = 0;
  const offsets = toasts.map((toast) => {
    const offset = below;
    if (toast.transitionStatus !== "ending" && !toast.limited) below += (toast.height ?? 0) + GAP;
    return offset;
  });
  return (
    <Toast.Portal container={container}>
      <Toast.Viewport className="toast-viewport">
        {toasts.map((toast, at) => {
          const eid: string | undefined = toast.data?.eid;
          return (
            <Toast.Root
              key={toast.id}
              toast={toast}
              swipeDirection="up"
              className="toast"
              data-eid={eid}
              style={{ "--toast-y": `${offsets[at]}px` } as CSSProperties}
              render={(props) => <Float {...props} />}
            >
              <Toast.Content className="toast-body" data-swipe-ignore="">
                <Toast.Title className="toast-title" />
                <Toast.Description className="toast-text" />
              </Toast.Content>
              <Toast.Close className="toast-x" aria-label="Dismiss" data-eid={eid && `${eid}.dismiss`}>
                <X size={14} strokeWidth={1.75} aria-hidden />
              </Toast.Close>
            </Toast.Root>
          );
        })}
      </Toast.Viewport>
    </Toast.Portal>
  );
}
