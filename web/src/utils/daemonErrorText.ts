import i18n from "i18next";
import { commandLimitErrorText } from "./commandLimit";
import { codedErrorText } from "./noAnswer";
import { resumeRefusalErrorText } from "./resumeRefusal";

type DaemonErrorShape = { code?: unknown; message?: unknown; details?: unknown };

const DAEMON_ERROR_KEY_BY_CODE: Record<string, string> = {
  delivery_in_progress: "common:daemonErrors.delivery_in_progress",
  delivery_ambiguous: "common:daemonErrors.delivery_ambiguous",
  already_delivered: "common:daemonErrors.already_delivered",
  shutdown_in_progress: "common:daemonErrors.shutdown_in_progress",
  runtime_shutting_down: "common:daemonErrors.shutdown_in_progress",
  daemon_unavailable: "common:daemonErrors.daemon_unavailable",
  path_not_found: "common:daemonErrors.path_not_found",
  not_dir: "common:daemonErrors.not_dir",
  invalid_project_root: "common:daemonErrors.invalid_project_root",
  no_enabled_recipients: "common:daemonErrors.no_enabled_recipients",
  file_too_large: "common:daemonErrors.file_too_large",
  avatar_too_large: "common:daemonErrors.avatar_too_large",
  avatar_unsupported_type: "common:daemonErrors.avatar_unsupported_type",
  branding_asset_too_large: "common:daemonErrors.branding_asset_too_large",
  group_copy_too_large: "common:daemonErrors.group_copy_too_large",
  branding_asset_unsupported_type: "common:daemonErrors.branding_asset_unsupported_type",
  group_copy_invalid_package: "common:daemonErrors.group_copy_invalid_package",
  actor_browser_busy: "common:daemonErrors.actor_browser_busy",
  kilo_terminal_options: "actors:kiloManagedModelHint",
  actor_switch_pending: "common:daemonErrors.actor_switch_pending",
  // Keep sign-in codes with a copyable command unmapped. utils/commandError.ts
  // uses the leading code to select the command and localized guidance.
  qoder_login_required: "common:daemonErrors.qoder_login_required",
  vibe_credentials_required: "common:daemonErrors.vibe_credentials_required",
  droid_login_required: "common:daemonErrors.droid_login_required",
  omp_setup_required: "common:daemonErrors.omp_setup_required",
  runtime_retired: "common:daemonErrors.runtime_retired",
};

const LIMIT_REQUIRED_CODES = new Set([
  "avatar_too_large",
  "branding_asset_too_large",
  "group_copy_too_large",
]);

const ACCEPTED_TYPES_REQUIRED_CODES = new Set([
  "avatar_unsupported_type",
  "branding_asset_unsupported_type",
]);

function asString(value: unknown): string {
  return typeof value === "string" ? value : value == null ? "" : String(value);
}

function formatByteLimit(value: unknown): string {
  if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) return "";
  const mib = 1024 * 1024;
  const gib = 1024 * mib;
  if (value % gib === 0) return `${value / gib} GiB`;
  if (value % mib === 0) return `${value / mib} MiB`;
  if (value % 1024 === 0) return `${value / 1024} KiB`;
  return `${Math.trunc(value)} bytes`;
}

function readAcceptedTypes(details: unknown): string {
  if (!details || typeof details !== "object") return "";
  const accepted = (details as { accepted?: unknown }).accepted;
  if (!Array.isArray(accepted)) return "";
  return accepted
    .filter((item): item is string => typeof item === "string" && item !== "")
    .join(", ");
}

function readMaxBytesLimit(details: unknown): string {
  if (!details || typeof details !== "object") return "";
  return formatByteLimit((details as { max_bytes?: unknown }).max_bytes);
}

/**
 * Formats daemon API errors for user-facing banners, mapping actionable codes to
 * localized guidance.
 */
export function formatDaemonError(
  error: DaemonErrorShape | null | undefined,
  fallback?: string,
): string {
  const code = asString(error?.code).trim();
  const message = asString(error?.message).trim();
  // Which change refused the start, then what the user can do.
  const translate = (key: string, options?: Record<string, unknown>) =>
    String(i18n.t(key, options));
  const refusal = i18n.isInitialized
    ? (resumeRefusalErrorText(translate, error) ?? commandLimitErrorText(translate, error))
    : null;
  if (refusal) return refusal;
  const key = Object.prototype.hasOwnProperty.call(DAEMON_ERROR_KEY_BY_CODE, code)
    ? DAEMON_ERROR_KEY_BY_CODE[code]
    : "";
  if (key && i18n.isInitialized && i18n.exists(key)) {
    if (LIMIT_REQUIRED_CODES.has(code)) {
      const limit = readMaxBytesLimit(error?.details);
      if (limit) {
        return i18n.t(key, { code, limit });
      }
    } else if (ACCEPTED_TYPES_REQUIRED_CODES.has(code)) {
      const types = readAcceptedTypes(error?.details);
      if (types) {
        return i18n.t(key, { code, types });
      }
    } else if (code === "kilo_terminal_options") {
      // A Group start names the member whose command to fix.
      const actorId =
        error?.details && typeof error.details === "object"
          ? asString((error.details as { actor_id?: unknown }).actor_id).trim()
          : "";
      const text = i18n.t(key, { code });
      return actorId ? `${actorId}: ${text}` : text;
    } else {
      return i18n.t(key, { code });
    }
  }
  if (fallback !== undefined) {
    return message || fallback;
  }
  return codedErrorText({ code, message });
}
