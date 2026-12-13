import { useModalStore } from "./useModalStore";
import { useResourcePanelStore } from "./useResourcePanelStore";
import { useUIStore } from "./useUIStore";

let externalNavigationCount = 0;

export function noteExternalMessageNavigation(): void {
  externalNavigationCount += 1;
  const modals = useModalStore.getState();
  if (modals.modals.search) modals.closeModal("search");
}

export function externalMessageNavigationCount(): number {
  return externalNavigationCount;
}

export function revealMessageConversation(groupId: string, external: boolean): void {
  const ui = useUIStore.getState();
  ui.setActiveTab("chat");
  ui.setGroupWorkView(groupId, "messages");
  if (ui.isSmallScreen) {
    ui.setSidebarOpen(false);
    ui.setChatMobileSurface(groupId, "messages");
  }
  if (!external) return;
  noteExternalMessageNavigation();
  const modals = useModalStore.getState();
  if (modals.presentationViewer) modals.setPresentationViewer(null);
  const resources = useResourcePanelStore.getState();
  const panel = resources.groups[groupId];
  if (
    panel?.open &&
    (ui.isSmallScreen || panel.maximized || (panel.tabs.length > 0 && resources.dock === "left"))
  )
    resources.setOpen(groupId, false);
}

/** Leave an existing link in the same Group intact. */
export function selectMessageUrlGroup(
  groupId: string,
  opening?: { eventId: string; signal: AbortSignal },
): void {
  if (typeof window === "undefined") return;
  const url = new URL(window.location.href);
  if (url.searchParams.get("group") === groupId) {
    if (!opening || url.searchParams.has("event") || url.searchParams.has("tab")) return;
  }
  // A reload during the read must still know which message to show. A failed
  // or cancelled read may only retire its own provisional address.
  setMessageUrl(url, groupId, opening?.eventId);
  if (opening) {
    opening.signal.addEventListener(
      "abort",
      () => {
        const current = new URL(window.location.href);
        if (
          current.searchParams.get("group") === groupId &&
          current.searchParams.get("event") === opening.eventId
        )
          setMessageUrl(current, groupId);
      },
      { once: true },
    );
  }
}

export function showMessageWindowInUrl(groupId: string, eventId: string): void {
  if (typeof window === "undefined") return;
  setMessageUrl(new URL(window.location.href), groupId, eventId);
}

function setMessageUrl(url: URL, groupId: string, eventId?: string): void {
  url.searchParams.set("group", groupId);
  if (eventId) {
    url.searchParams.set("event", eventId);
    url.searchParams.set("tab", "chat");
  } else {
    url.searchParams.delete("event");
    url.searchParams.delete("tab");
  }
  if (url.href !== window.location.href)
    window.history.replaceState(window.history.state, "", url.pathname + url.search + url.hash);
}
