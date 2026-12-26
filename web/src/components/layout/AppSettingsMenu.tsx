import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AccountIcon, SettingsIcon, SmartphoneIcon } from "../Icons";
import { IconButton } from "../ui/icon-button";
import { Popover, PopoverContent, PopoverTrigger } from "../ui/popover";
import { AppearancePreferences, type AppearancePreferencesProps } from "./AppearancePreferences";
import { SupportLink } from "./SupportLink";

export function AppSettingsMenu({
  canAccessAccount,
  accountLabel,
  canOpenSettings,
  onOpenAccount,
  onOpenPhoneAccess,
  onOpenSettings,
  ...appearance
}: AppearancePreferencesProps & {
  canAccessAccount: boolean;
  accountLabel?: string | null;
  canOpenSettings: boolean;
  onOpenAccount: () => void;
  onOpenPhoneAccess: () => void;
  onOpenSettings: () => void;
}) {
  const { t } = useTranslation("layout");
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const openingDialog = useRef(false);
  const row =
    "flex min-h-10 w-full items-center gap-2.5 rounded-[10px] px-2 text-left text-sm text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg)] disabled:opacity-45 focus-visible:outline-2 pointer-coarse:min-h-11";
  const divider = <div className="my-1 border-t border-[var(--glass-border-subtle)]" />;
  const initial = accountLabel?.trim().charAt(0).toUpperCase();

  useEffect(() => {
    const trigger = triggerRef.current;
    if (!open || !trigger) return;
    // CSS owns the header breakpoint, including sidebar resizing and text scaling.
    // Close the portalled panel if its desktop trigger becomes hidden.
    const observer = new ResizeObserver(() => {
      if (!trigger.getClientRects().length) setOpen(false);
    });
    observer.observe(trigger);
    return () => observer.disconnect();
  }, [open]);

  const openDialog = (action: () => void) => {
    openingDialog.current = true;
    triggerRef.current?.focus();
    setOpen(false);
    action();
  };

  return (
    <Popover
      open={open}
      onOpenChange={(value) => {
        openingDialog.current = false;
        setOpen(value);
      }}
    >
      <PopoverTrigger asChild>
        <IconButton
          ref={triggerRef}
          type="button"
          variant="ghost"
          size="sm"
          label={t("settingsAndMore")}
          className="relative text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)] data-[state=open]:bg-[var(--glass-tab-bg)] data-[state=open]:text-[var(--color-text-primary)]"
          data-app-settings-trigger
        >
          <SettingsIcon size={18} strokeWidth={1.25} />
        </IconButton>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        sideOffset={8}
        collisionPadding={12}
        className="w-[300px] max-w-[calc(100vw-24px)] rounded-[14px] p-2"
        aria-label={t("settingsAndMore")}
        data-app-settings-menu
        onEscapeKeyDown={(event) => event.stopPropagation()}
        onCloseAutoFocus={(event) => {
          if (openingDialog.current) event.preventDefault();
        }}
      >
        {/* Account and all settings open dialogs, so they carry no arrow; their icons share
            one slot, so the two labels line up. The appearance choices come last, so
            unfolding them pushes nothing down. */}
        {canAccessAccount ? (
          <button
            type="button"
            className={`${row} py-2`}
            onClick={() => openDialog(onOpenAccount)}
            data-app-settings-account
          >
            <span
              aria-hidden="true"
              className="flex size-8 shrink-0 items-center justify-center rounded-full bg-[var(--glass-tab-bg)] text-[13px] font-semibold text-[var(--color-text-secondary)]"
            >
              {initial || <AccountIcon size={16} />}
            </span>
            <span className="min-w-0 flex-1 text-left">
              <span className="block">{t("account")}</span>
              {accountLabel ? (
                <span
                  className="block truncate text-xs text-[var(--color-text-muted)]"
                  title={t("linkedAccount", { account: accountLabel })}
                >
                  {accountLabel}
                </span>
              ) : null}
            </span>
          </button>
        ) : null}
        {/* Remote access lives under Web Access, a name few people connect with their phone. */}
        {canAccessAccount ? (
          <button
            type="button"
            className={row}
            onClick={() => openDialog(onOpenPhoneAccess)}
            data-app-settings-phone
          >
            <span
              aria-hidden="true"
              className="flex size-8 shrink-0 items-center justify-center text-[var(--color-text-secondary)]"
            >
              <SmartphoneIcon size={17} />
            </span>
            <span className="flex-1">{t("openOnPhone")}</span>
          </button>
        ) : null}
        <button
          type="button"
          className={row}
          disabled={!canOpenSettings}
          onClick={() => openDialog(onOpenSettings)}
          data-app-settings-open-all
        >
          <span
            aria-hidden="true"
            className="flex size-8 shrink-0 items-center justify-center text-[var(--color-text-secondary)]"
          >
            <SettingsIcon size={17} />
          </span>
          <span className="flex-1">{t("allSettings")}</span>
        </button>
        <SupportLink className={row} onOpen={() => setOpen(false)}>
          {(icon, label) => (
            <>
              <span
                aria-hidden="true"
                className="flex size-8 shrink-0 items-center justify-center text-[var(--color-text-secondary)]"
              >
                {icon}
              </span>
              <span className="flex-1">{label}</span>
            </>
          )}
        </SupportLink>
        {divider}
        <AppearancePreferences {...appearance} />
      </PopoverContent>
    </Popover>
  );
}
