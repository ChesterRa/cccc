// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { AppHeader, type AppHeaderProps } from "./AppHeader";
import { MobileMenuSheet } from "./MobileMenuSheet";
import { useModalStore } from "../../stores/useModalStore";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: "en", resolvedLanguage: "en", changeLanguage: vi.fn() },
  }),
}));

const noop = () => undefined;
const headerProps: AppHeaderProps = {
  theme: "light",
  textScale: 100,
  onThemeChange: noop,
  onTextScaleChange: noop,
  selectedGroupId: "group-1",
  groupDoc: null,
  selectedGroupRunning: true,
  selectedGroupRuntimeStatus: null,
  sseStatus: "connected",
  onOpenSidebar: noop,
  onOpenGroupEdit: noop,
  onOpenSearch: noop,
  onOpenContext: noop,
  onOpenSettings: noop,
  canAccessAccount: true,
  onOpenAccount: noop,
  onOpenPhoneAccess: noop,
  onOpenMobileMenu: noop,
};

let root: Root;
let host: HTMLDivElement;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  useModalStore.setState({ presentationAttention: {} });
});

it("marks ⋮ when Presentation needs a look, for the phones that keep Presentation there", async () => {
  await act(async () =>
    root.render(<AppHeader {...headerProps} voiceKey={<span data-voice-header-key />} />),
  );
  const identity = host.querySelector("[data-group-header-identity]")!;
  expect(
    identity
      .querySelector("[data-sidebar-toggle]")
      ?.nextElementSibling?.hasAttribute("data-voice-header-key"),
  ).toBe(true);
  const menu = () => host.querySelector("[data-group-header-menu]")!;
  expect(menu().querySelector("[data-status-dot]")).toBeNull();
  await act(async () =>
    useModalStore.setState({ presentationAttention: { "group-1": { "slot-1": true } } }),
  );
  const dot = menu().querySelector("[data-status-dot]");
  // Shown only below 440 px, where the Presentation key itself has moved into the menu.
  expect(dot?.className).toContain("min-[440px]:hidden");
  // Another Group's attention does not mark this one.
  await act(async () =>
    useModalStore.setState({ presentationAttention: { "group-2": { "slot-1": true } } }),
  );
  expect(menu().querySelector("[data-status-dot]")).toBeNull();
});

it("leaves ⋮ unmarked where no voice key took Presentation's place", async () => {
  useModalStore.setState({ presentationAttention: { "group-1": { "slot-1": true } } });
  await act(async () => root.render(<AppHeader {...headerProps} />));
  expect(host.querySelector("[data-group-header-menu] [data-status-dot]")).toBeNull();
});

it("marks Chet attention on the phone's sidebar key", async () => {
  await act(async () => root.render(<AppHeader {...headerProps} chetAttention />));
  const sidebarKey = host.querySelector("[data-sidebar-toggle]")!;
  expect(sidebarKey.querySelector("[data-chet-attention]")).not.toBeNull();
  expect(sidebarKey.getAttribute("aria-label")).toContain("Chet · codexVoiceAttention");
  expect(host.querySelector("[data-voice-header-key]")).toBeNull();
});

it("lists Presentation in the phone menu below 440 px, opening it and closing the menu", async () => {
  const onOpen = vi.fn();
  const onClose = vi.fn();
  await act(async () =>
    root.render(
      <MobileMenuSheet
        isOpen
        theme="light"
        textScale={100}
        selectedGroupId="group-1"
        groupDoc={null}
        selectedGroupRunning
        onClose={onClose}
        presentation={{ attention: true, onOpen }}
        onThemeChange={noop}
        onTextScaleChange={noop}
        onOpenSearch={noop}
        onOpenContext={noop}
        onOpenSettings={noop}
        canAccessAccount={false}
        onOpenAccount={noop}
      />,
    ),
  );
  const entry = document.querySelector<HTMLButtonElement>("[data-mobile-menu-presentation]")!;
  expect(entry.className).toContain("min-[440px]:hidden");
  expect(entry.textContent).toContain("chat:presentationTitle");
  expect(entry.querySelector("[data-status-dot]")).not.toBeNull();
  await act(async () => entry.click());
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(onOpen).toHaveBeenCalledTimes(1);
});
