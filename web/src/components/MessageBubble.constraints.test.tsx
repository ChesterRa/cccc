// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

import { useGroupStore } from "../stores/useGroupStore";
import type { LedgerEvent } from "../types";
import { MessageBubble } from "./MessageBubble";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string>) =>
      key === "constraints.recorded" ? `Recorded: ${values?.text}` : key,
    i18n: { language: "en", resolvedLanguage: "en" },
  }),
}));

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  useGroupStore.setState({
    selectedGroupId: "g1",
    groupContext: {
      coordination: {
        brief: { constraints: ["No Chinese in release notes"] },
        constraints_rev: 1,
        constraint_meta: [{ id: "c1" }],
        constraint_sources: { c1: "said" },
      },
    },
  });
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  useGroupStore.setState({ selectedGroupId: "", groupContext: null });
});

function show(event: Partial<LedgerEvent>, props: { readOnly?: boolean; groupId?: string } = {}) {
  act(() =>
    root.render(
      <MessageBubble
        event={{
          id: "said",
          kind: "chat.message",
          by: "user",
          data: { text: "Keep Chinese out of the release notes.", to: ["lead"] },
          ...event,
        }}
        actorById={new Map()}
        actors={[]}
        displayNameMap={new Map()}
        agentState={null}
        taskById={new Map()}
        isDark={false}
        groupId={props.groupId ?? "g1"}
        groupLabelById={{}}
        readOnly={props.readOnly}
        onReply={() => undefined}
        onShowRecipients={() => undefined}
        onOpenSource={() => undefined}
      />,
    ),
  );
  return host.querySelector("[data-message-constraints]")?.textContent ?? null;
}

it("shows under the user's message what was recorded from it", () => {
  expect(show({})).toContain("Recorded: No Chinese in release notes");
  expect(show({ id: "another" })).toBeNull();
});

it("shows nothing where the page only quotes the message or the message is not the user's", () => {
  expect(show({}, { readOnly: true })).toBeNull();
  expect(show({ by: "lead" })).toBeNull();
  expect(show({}, { groupId: "g2" })).toBeNull();
});
