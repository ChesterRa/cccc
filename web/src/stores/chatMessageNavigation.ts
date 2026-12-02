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

/** Leave a cold link intact. A warm Group switch clears the former Group's center. */
export function selectMessageUrlGroup(groupId: string): void {
  if (typeof window === "undefined") return;
  const url = new URL(window.location.href);
  if (url.searchParams.get("group") === groupId) return;
  url.searchParams.set("group", groupId);
  url.searchParams.delete("event");
  url.searchParams.delete("tab");
  window.history.replaceState(window.history.state, "", url.pathname + url.search + url.hash);
}

export function showMessageWindowInUrl(groupId: string, eventId: string): void {
  if (typeof window === "undefined") return;
  const url = new URL(window.location.href);
  url.searchParams.set("group", groupId);
  url.searchParams.set("event", eventId);
  url.searchParams.set("tab", "chat");
  window.history.replaceState(window.history.state, "", url.pathname + url.search + url.hash);
}
