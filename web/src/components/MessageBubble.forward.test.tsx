import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vite-plus/test";
import { MessageBubble } from "./MessageBubble";
import type { LedgerEvent } from "../types";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string>) =>
      values?.label ? `${key}: ${values.label}` : key,
  }),
}));

function render(event: Partial<LedgerEvent>) {
  return renderToStaticMarkup(
    <MessageBubble
      event={{ id: "message", kind: "chat.message", by: "user", ...event }}
      actorById={new Map()}
      actors={[]}
      displayNameMap={new Map()}
      agentState={null}
      taskById={new Map()}
      isDark={false}
      groupId="g_local"
      groupLabelById={{ g_local: "This Group", g_other: "Other Group" }}
      onReply={() => undefined}
      onRelay={() => undefined}
      onShowRecipients={() => undefined}
      onOpenSource={() => undefined}
    />,
  );
}

it("names a forward's source Group only when it is another one", () => {
  const forward = (source: string) =>
    render({
      data: { text: "Check", to: ["worker"], src_group_id: source, src_event_id: "original" },
    });
  expect(forward("g_local")).toMatch(/<button[^>]*>[^]*?relayedOriginal[^]*?<\/button>/);
  expect(forward("g_local")).not.toContain("relayedFrom");
  expect(forward("g_other")).toContain("relayedFrom: Other Group");
});

it("offers Forward only once the message is saved, since the copy links to it", () => {
  const offered = (event: Partial<LedgerEvent>) => /relay/.test(render(event));
  const data = { text: "Report", to: ["worker"] };
  expect(offered({ data })).toBe(true);
  expect(offered({ id: "local_upload", data: { ...data, _optimistic: true } })).toBe(false);
  expect(offered({ id: "stream:reply", by: "worker", _streaming: true, data })).toBe(false);
});
