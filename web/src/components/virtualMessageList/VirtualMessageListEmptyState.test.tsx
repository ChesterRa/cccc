// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import { VirtualMessageListEmptyState } from "./VirtualMessageListEmptyState";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

describe("VirtualMessageListEmptyState", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("offers one explicit history request when older filtered results may exist", async () => {
    const loadMore = vi.fn();
    await act(async () =>
      root.render(
        <VirtualMessageListEmptyState
          isLoadingHistory={false}
          hasMoreHistory
          isFilteredEmpty
          onLoadMore={loadMore}
        />,
      ),
    );

    const button = host.querySelector("button");
    expect(host.textContent).toContain("noResults");
    expect(button?.textContent).toBe("loadOlderResults");
    button?.click();
    expect(loadMore).toHaveBeenCalledOnce();
  });

  const renderEmpty = (props: Partial<Parameters<typeof VirtualMessageListEmptyState>[0]>) =>
    act(async () =>
      root.render(
        <VirtualMessageListEmptyState
          isLoadingHistory={false}
          hasMoreHistory={false}
          isFilteredEmpty={false}
          {...props}
        />,
      ),
    );

  it("hands the composer the opening message that was picked", async () => {
    const onUseStarter = vi.fn();
    await renderEmpty({ onUseStarter, runningMembers: 2 });
    const starters = [...host.querySelectorAll<HTMLButtonElement>("[data-chat-starter]")];
    expect(starters.map((starter) => starter.textContent)).toEqual([
      "starterChallengeTitlestarterChallengeBody",
      "starterSplitTitlestarterSplitBody",
    ]);
    expect(host.textContent).not.toContain("starterAddSecond");
    starters[0].click();
    expect(onUseStarter).toHaveBeenCalledExactlyOnceWith("starterChallengeText");
  });

  it("suggests a second member only to a Group that has one", async () => {
    const quickAdd = vi.fn((fallback) => fallback);
    await renderEmpty({ onUseStarter: vi.fn(), runningMembers: 1, soleMember: true, quickAdd });
    expect(host.querySelectorAll("[data-chat-starter]")).toHaveLength(1);
    expect(host.textContent).toContain("starterSoloTitle");
    expect(host.textContent).toContain("starterAddSecond");

    // Two members, one of them stopped: the work needs one, and adding a third is no help.
    await renderEmpty({ onUseStarter: vi.fn(), runningMembers: 1, quickAdd });
    expect(host.textContent).toContain("starterSoloTitle");
    expect(host.textContent).not.toContain("starterAddSecond");
  });

  it("still offers a second member, and says who needs a terminal, before a starter fits", async () => {
    const quickAdd = () => <button data-key>add</button>;
    await renderEmpty({ soleMember: true, quickAdd, memberNotices: <b>codex-1 waits</b> });
    expect(host.querySelector("[data-chat-starter]")).toBeNull();
    expect(host.querySelector("[data-key]")).not.toBeNull();
    expect(host.textContent).toContain("codex-1 waits");

    // Filtered or before a Group is chosen, neither belongs here.
    await renderEmpty({
      soleMember: true,
      quickAdd,
      memberNotices: <b>codex-1 waits</b>,
      isFilteredEmpty: true,
    });
    expect(host.querySelector("[data-key]")).toBeNull();
    expect(host.textContent).not.toContain("codex-1 waits");
  });

  it("offers no opening where it could not be used or would not apply", async () => {
    await renderEmpty({ runningMembers: 2 });
    expect(host.textContent).toContain("emptyStateTitle");
    expect(host.querySelector("button")).toBeNull();

    // A message of its own, such as the hint shown before any Group is selected, stands alone.
    await renderEmpty({
      onUseStarter: vi.fn(),
      runningMembers: 2,
      emptyMessage: "noGroupSelected",
    });
    expect(host.textContent).toBe("noGroupSelected");

    await renderEmpty({ onUseStarter: vi.fn(), runningMembers: 2, isFilteredEmpty: true });
    expect(host.textContent).toBe("noResults");
  });

  it("shows progress instead of another request while history is loading", async () => {
    await act(async () =>
      root.render(
        <VirtualMessageListEmptyState
          isLoadingHistory
          hasMoreHistory
          isFilteredEmpty={false}
          onLoadMore={vi.fn()}
        />,
      ),
    );

    expect(host.textContent).toContain("loadingHistory");
    expect(host.querySelector("button")).toBeNull();
  });
});
