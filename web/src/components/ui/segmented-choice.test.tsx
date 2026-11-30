// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { SegmentedChoice } from "./segmented-choice";

describe("SegmentedChoice", () => {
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

  it("lets wrapping choices break long localized and unbroken labels without overflow while keeping filled choices single-line", async () => {
    await act(async () =>
      root.render(
        <SegmentedChoice
          fill={false}
          ariaLabel="Guidance actor scope"
          value="long-actor"
          onChange={vi.fn()}
          options={[
            { value: "foreman", label: "フォアマンのみ" },
            { value: "broadcast", label: "有効なすべてのエージェントにブロードキャストする" },
            {
              value: "long-actor",
              label: "unbroken_actor_slug_0123456789_very_long_custom_member_name",
            },
          ]}
        />,
      ),
    );
    const wrapRadios = [...host.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    expect(wrapRadios).toHaveLength(3);
    for (const radio of wrapRadios) {
      expect(radio.className).toContain("whitespace-normal");
      expect(radio.className).toContain("[overflow-wrap:anywhere]");
      expect(radio.className).toContain("max-w-full");
      expect(radio.className).toContain("min-h-[30px]");
      expect(radio.className).not.toContain("truncate");
      expect(radio.className).not.toContain("break-words");
    }

    await act(async () =>
      root.render(
        <SegmentedChoice
          fill
          ariaLabel="Body font"
          value="mono"
          onChange={vi.fn()}
          options={[
            { value: "proportional", label: "Proportional" },
            { value: "mono", label: "Mono" },
          ]}
        />,
      ),
    );
    const fillRadios = [...host.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    expect(fillRadios).toHaveLength(2);
    for (const radio of fillRadios) {
      expect(radio.className).toContain("truncate");
      expect(radio.className).toContain("h-[30px]");
    }
  });

  it("does not report clicking the already checked radio as a new choice", async () => {
    const onChange = vi.fn();
    await act(async () =>
      root.render(
        <SegmentedChoice
          fill={false}
          ariaLabel="Scope"
          value="off"
          onChange={onChange}
          options={[
            { value: "off", label: "Off" },
            { value: "all", label: "All" },
          ]}
        />,
      ),
    );
    const radios = [...host.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    await act(async () => radios[0].click());
    expect(onChange).not.toHaveBeenCalled();
    await act(async () => radios[1].click());
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith("all");
  });
});
