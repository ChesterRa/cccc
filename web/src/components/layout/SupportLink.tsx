import type { ReactNode } from "react";
import { ExternalLink } from "lucide-react";
import { useTranslation } from "react-i18next";
import { normalizeLanguageCode } from "../../i18n/languages";
import { LcdIcon } from "../Icons";

/** A menu row that opens the public help page. The only URL parameter is the page language. */
export function SupportLink({
  className,
  onOpen,
  children,
}: {
  className: string;
  onOpen: () => void;
  /** Lays the icon and label out as the other rows of this menu do. */
  children: (icon: ReactNode, label: string) => ReactNode;
}) {
  const { t } = useTranslation("layout");
  // i18n puts the page language on the document before anything renders in it.
  const lang = normalizeLanguageCode(document.documentElement.lang);
  return (
    <a
      href={`https://account.cccc.sh/support?lang=${lang}`}
      target="_blank"
      rel="noreferrer"
      className={className}
      onClick={onOpen}
      data-support-link
    >
      {children(
        <LcdIcon icon={ExternalLink} glyph="external-link" className="h-[18px] w-[18px]" />,
        t("helpAndFeedback"),
      )}
    </a>
  );
}
