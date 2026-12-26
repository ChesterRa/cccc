import QRCode from "qrcode";
import { useEffect, useState } from "react";

import { SettingsNotice } from "./SettingsKit";

/** Draws `value` as a QR code in this browser. */
export function QrCode({
  value,
  alt,
  loadingLabel,
  errorLabel,
  sizeClass = "h-56 w-56",
}: {
  value: string;
  alt: string;
  loadingLabel: string;
  errorLabel: string;
  sizeClass?: string;
}) {
  const content = value.trim();
  // Kept with the text it was drawn from: an old code must not show for a new value.
  const [drawn, setDrawn] = useState({ content: "", dataUrl: "", error: "" });
  const { dataUrl, error } = drawn.content === content ? drawn : { dataUrl: "", error: "" };

  useEffect(() => {
    let cancelled = false;
    if (!content) return;

    void QRCode.toDataURL(content, {
      errorCorrectionLevel: "M",
      margin: 2,
      width: 320,
      color: { dark: "#334155", light: "#ffffff" },
    })
      .then((nextUrl) => {
        if (!cancelled) setDrawn({ content, dataUrl: nextUrl, error: "" });
      })
      .catch((nextError: unknown) => {
        const message = nextError instanceof Error ? nextError.message : String(nextError);
        if (!cancelled) setDrawn({ content, dataUrl: "", error: message });
      });

    return () => {
      cancelled = true;
    };
  }, [content]);

  if (error) {
    return (
      <SettingsNotice tone="error" role={null} className="break-words">
        {errorLabel}: {error}
      </SettingsNotice>
    );
  }

  const frame = `${sizeClass} rounded-lg border border-black/10 bg-white p-2`;
  if (!dataUrl) {
    return (
      <div
        className={`${frame} flex items-center justify-center text-xs text-[var(--color-text-muted)]`}
      >
        {loadingLabel}
      </div>
    );
  }

  return <img src={dataUrl} alt={alt} className={frame} />;
}
