import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import type { Actor } from "../types";
import { CHET_NAME, CHET_PRINCIPAL } from "../utils/chetIdentity";
import { CHAT_RESERVED_NAMES, memberDisplayNames } from "../utils/memberDisplayNames";

/** Keep labels stable across message updates, and distinct from selectors and the reader. */
export function useActorDisplayNameMap(
  actors: readonly Pick<Actor, "id" | "title">[],
): Map<string, string> {
  const { t } = useTranslation("chat");
  const user = t("senderUser");
  const you = t("messageAuthorYou");
  const system = t("searchSenderSystem");
  return useMemo(
    () => memberDisplayNames(actors, [...CHAT_RESERVED_NAMES, user, you, system]),
    [actors, user, you, system],
  );
}

/**
 * Get display name for a recipient token.
 * Special tokens (@all, @foreman, @peers, user) are returned as-is; Chet's stored
 * identity reads as its name.
 */
export function getRecipientDisplayName(
  token: string,
  displayNameMap: Map<string, string>,
): string {
  if (token === CHET_PRINCIPAL) return CHET_NAME;
  if (token.startsWith("@") || token === "user") {
    return token;
  }
  return displayNameMap.get(token) || token;
}
