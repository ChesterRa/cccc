import type { ChatFilter } from "../../stores/useUIStore";

export function resolveChatListHistoryState(input: {
  selectedGroupId: string;
  chatFilter: ChatFilter;
  senderFiltered?: boolean;
  filteredMessageCount: number;
  hasAnyChatMessages: boolean;
  inChatWindow: boolean;
  hasLoadedTail: boolean;
  hasMoreHistory: boolean;
  isLoadingHistory: boolean;
}): { isLoadingHistory: boolean; hasMoreHistory: boolean; isFilteredEmpty: boolean } {
  if (!input.selectedGroupId) {
    return { isLoadingHistory: false, hasMoreHistory: false, isFilteredEmpty: false };
  }
  // A window opens with its messages loaded. While another message is on its way it stays as
  // it is, and reading forward shows its own progress at the end.
  if (input.inChatWindow) {
    return { isLoadingHistory: false, hasMoreHistory: false, isFilteredEmpty: false };
  }
  const isFilteredEmpty =
    input.hasLoadedTail &&
    (input.chatFilter !== "all" || input.senderFiltered === true) &&
    input.filteredMessageCount <= 0 &&
    (input.hasAnyChatMessages || input.senderFiltered === true);
  return {
    isLoadingHistory: input.isLoadingHistory,
    hasMoreHistory: !input.hasLoadedTail || input.hasMoreHistory,
    isFilteredEmpty,
  };
}
