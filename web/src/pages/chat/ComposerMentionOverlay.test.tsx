import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vite-plus/test";
import { getActorAccentIndex } from "../../types";
import { ComposerMentionOverlay } from "./ComposerMentionOverlay";

it("tints a chosen agent with its name colour and leaves selectors and Groups without one", () => {
  const text = "请 @Worker 和 @all 看 #Target Repo";
  const at = (token: string) => text.indexOf(token);
  const markup = renderToStaticMarkup(
    <ComposerMentionOverlay
      text={text}
      agentTokens={[
        {
          actorId: "worker",
          token: "@Worker",
          start: at("@Worker"),
          end: at("@Worker") + 7,
          scope: "selected",
        },
        {
          actorId: "@all",
          token: "@all",
          start: at("@all"),
          end: at("@all") + 4,
          scope: "selected",
        },
      ]}
      groupTokens={[]}
      taskTokens={[]}
      scrollTop={0}
      textLayout="whitespace-pre-wrap break-words px-4 py-3"
      minHeight="2rem"
      maxHeight="10rem"
      fontSize={13}
      lineHeight={20}
    />,
  );
  expect(markup).toContain(
    `<span data-composer-mention="agent" data-mention-accent="${getActorAccentIndex("worker")}">@Worker</span>`,
  );
  expect(markup).toContain('<span data-composer-mention="agent">@all</span>');
});

it("tints known task IDs in prose and leaves code, links, paths and unknown IDs plain", () => {
  const text = [
    "关于 t005：T006、T999、name_T005、T005x",
    "`T005` [T005](https://example.test/T005) docs/T005/notes.md",
    "```text",
    "T005",
    "```",
    "T005",
  ].join("\n");
  const markup = renderToStaticMarkup(
    <ComposerMentionOverlay
      text={text}
      agentTokens={[]}
      groupTokens={[]}
      taskTokens={[
        { id: "T005", muted: false },
        { id: "T006", muted: true },
      ]}
      pathRoot="/repo"
      scrollTop={0}
      textLayout="whitespace-pre-wrap break-words px-4 py-3"
      minHeight="2rem"
      maxHeight="10rem"
      fontSize={13}
      lineHeight={20}
    />,
  );
  expect(markup).toContain('<span data-composer-task="T005">t005</span>');
  expect(markup).toContain('<span data-composer-task="T006" data-status-tone="muted">T006</span>');
  expect(markup.match(/data-composer-task=/g)).toHaveLength(3);
});
