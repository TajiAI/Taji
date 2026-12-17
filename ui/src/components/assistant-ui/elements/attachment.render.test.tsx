// A sent image's thumbnail: drawn off its content, never an object URL of the file it still holds.
import { registerDom } from "@taji/kit/test/dom";
import { expect, spyOn, test } from "bun:test";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { AssistantRuntimeProvider, ThreadPrimitive, useExternalStoreRuntime } = await import("@assistant-ui/react");
const { UserMessageAttachments } = await import("./attachment.aui");

const IMAGE = "data:image/png;base64,iVBORw0KGgo=";

test("a sent attachment holding its file and its content draws the content's data URL and makes no object URL", async () => {
  const made = spyOn(URL, "createObjectURL");
  const file = new File([new Uint8Array([1])], "AAPL 5m.png", { type: "image/png" });
  const message = {
    id: "m1",
    role: "user" as const,
    content: [{ type: "text" as const, text: "look" }],
    attachments: [{ id: "a1", type: "image" as const, name: "AAPL 5m.png", contentType: "image/png", file, status: { type: "complete" as const }, content: [{ type: "image" as const, image: IMAGE }] }],
  };
  const Runtime = () => {
    const runtime = useExternalStoreRuntime({ messages: [message], convertMessage: (one: typeof message) => one, onNew: async () => {} });
    return (
      <AssistantRuntimeProvider runtime={runtime}>
        <ThreadPrimitive.Messages components={{ UserMessage: UserMessageAttachments, AssistantMessage: () => null }} />
      </AssistantRuntimeProvider>
    );
  };
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Runtime />));
  expect(host.querySelector(".cp-attach-sent img")?.getAttribute("src")).toBe(IMAGE);
  expect(made).not.toHaveBeenCalled();
  await act(async () => root.unmount());
  host.remove();
  made.mockRestore();
});
