import { useEffect, useState, type ReactNode, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { ActorConfigTabs } from "../ActorConfigTabs";

/** Keep Web login management apart from reachability, preserving both sets of drafts. */
export function WebAccessSections({
  isActive,
  focus,
  focusRef,
  tokens,
  children,
}: {
  isActive: boolean;
  /** Open on the overview, scrolled to `focusRef`. */
  focus: boolean;
  focusRef: RefObject<HTMLElement | null>;
  tokens: ReactNode;
  children: ReactNode;
}) {
  const { t } = useTranslation("settings");
  const [section, setSection] = useState("overview");

  useEffect(() => {
    if (isActive && focus) setSection("overview");
  }, [focus, isActive]);

  useEffect(() => {
    if (!isActive || !focus || section !== "overview") return;
    let innerFrame = 0;
    const outerFrame = window.requestAnimationFrame(() => {
      innerFrame = window.requestAnimationFrame(() => {
        focusRef.current?.scrollIntoView({ block: "start", behavior: "smooth" });
      });
    });
    return () => {
      window.cancelAnimationFrame(outerFrame);
      if (innerFrame) window.cancelAnimationFrame(innerFrame);
    };
  }, [focus, focusRef, isActive, section]);

  return (
    <ActorConfigTabs
      ariaLabel={t("webAccess.title")}
      activeId={section}
      onChange={setSection}
      tabs={[
        {
          id: "overview",
          label: t("webAccess.overviewTab"),
          panel: <div className="space-y-5">{children}</div>,
        },
        { id: "tokens", label: t("webAccess.accessControlTitle"), panel: tokens },
      ]}
    />
  );
}
