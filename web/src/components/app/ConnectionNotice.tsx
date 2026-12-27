import { useTranslation } from "react-i18next";
import { reloadPageOnRequest } from "../../features/connect/reloadPage";
import { useCopyFeedback } from "../../hooks/useCopyFeedback";
import { isLoopbackHost } from "../modals/settings/webAccessReachabilityModel";
import { noticeActionClass, noticeFocusClass, TopNotice } from "./WebUpdateNotice";

const START_COMMAND = "cccc";
const START_GUIDE = "https://chesterra.github.io/cccc/guide/operations#start-at-sign-in";

export function GroupListNotice() {
  const { t } = useTranslation(["layout", "chat"]);
  return (
    <TopNotice message={t("chat:notifications.groupsUnavailable")}>
      <button
        type="button"
        data-lcd-key
        className={noticeActionClass}
        onClick={() => reloadPageOnRequest(t("webUpdateReloadConfirm"))}
      >
        {t("refreshPage")}
      </button>
    </TopNotice>
  );
}

/** Says that the page is from before CCCC stopped answering, and how to bring it back. */
export function ConnectionNotice({ host = window.location.hostname }: { host?: string }) {
  const { t } = useTranslation(["layout", "common"]);
  const copy = useCopyFeedback();
  if (!isLoopbackHost(host)) return <TopNotice message={t("connectionLost.elsewhere")} />;
  return (
    <TopNotice message={t("connectionLost.here")}>
      <a
        href={START_GUIDE}
        target="_blank"
        rel="noreferrer"
        className={`inline-flex min-h-9 items-center px-2 underline ${noticeFocusClass}`}
      >
        {t("connectionLost.guide")}
      </a>
      <button
        type="button"
        data-lcd-key
        className={noticeActionClass}
        onClick={() =>
          void copy(START_COMMAND, {
            successMessage: t("common:copied"),
            errorMessage: t("common:copyFailed"),
          })
        }
      >
        {t("connectionLost.copy")}
      </button>
    </TopNotice>
  );
}
