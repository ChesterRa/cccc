// @vitest-environment happy-dom

import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vite-plus/test";

import { ChatMentionMenu } from "./ChatMentionMenu";
import type { ComposerMentionSuggestion } from "./chatMentionSuggestions";

function optionTexts(items: ComposerMentionSuggestion[]) {
  const host = document.createElement("div");
  host.innerHTML = renderToStaticMarkup(
    <ChatMentionMenu
      isSmallScreen
      items={items}
      left={8}
      selectedIndex={0}
      onSelect={() => {}}
      onHover={() => {}}
    />,
  );
  return [...host.querySelectorAll("[role='option']")].map((option) => option.textContent);
}

it("shows the @all, @foreman and @peers selectors with one @ and agent titles as given", () => {
  expect(
    optionTexts([
      { kind: "agent", value: "writer", label: "Builder" },
      { kind: "agent", value: "lead", label: "@lead" },
      { kind: "agent", value: "@all", label: "@all" },
      { kind: "agent", value: "@foreman", label: "@foreman" },
      { kind: "agent", value: "@peers", label: "@peers" },
    ]),
  ).toEqual(["@Builder", "@@lead", "@all", "@foreman", "@peers"]);
});
