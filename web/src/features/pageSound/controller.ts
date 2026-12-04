import { useEffect, useSyncExternalStore } from "react";
import {
  currentPageSoundLevel,
  pageSoundPreference,
  subscribePageSoundPreference,
  type PageSoundLevel,
} from "../../stores/pageSound";
import {
  playPageSound,
  previewPageSound,
  probePageSound,
  stopPageSound,
  type PageSoundKind,
  type PageSoundResult,
} from "./player";
import { pageSoundEventKey, pageSoundPlayed, rememberPageSoundPlayed } from "./recent";
import { pageSoundSupport } from "./support";

// One page per browser profile and address plays the sound alerts: the page holding this Web
// Lock. Others wait in the lock's queue and take over when that page closes or stops.
const LOCK_NAME = "cccc-page-sound";

export interface PageSoundRuntime {
  /** This page plays the sounds, so it keeps the global event stream while hidden. */
  leader: boolean;
  /** The browser refused to start sound on this page; a click, a key or Test sound asks again. */
  needsTest: boolean;
}

let runtime: PageSoundRuntime = { leader: false, needsTest: false };
const listeners = new Set<() => void>();

function update(next: Partial<PageSoundRuntime>) {
  const merged = { ...runtime, ...next };
  if (merged.leader === runtime.leader && merged.needsTest === runtime.needsTest) return;
  runtime = merged;
  for (const notify of [...listeners]) notify();
}

export function subscribePageSoundRuntime(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function pageSoundRuntime(): PageSoundRuntime {
  return runtime;
}

export function usePageSoundRuntime(): PageSoundRuntime {
  return useSyncExternalStore(subscribePageSoundRuntime, pageSoundRuntime, pageSoundRuntime);
}

type Lock =
  | { state: "none" }
  | { state: "requested"; abort: AbortController }
  | { state: "held"; release: () => void };

let enabled = false; // the page may use sound alerts: Web mode known, not read-only, not embedded
let authBlocked = false; // access was refused; wait for the stream to open again
let frozen = false; // the browser froze this page; a frozen page at the head of the queue would block others
/**
 * Whether the browser lets this page start sound, from the silent probe or Test sound. waiting:
 * the last attempt did not play; the next click, key or Test sound asks again.
 */
let probe: "unknown" | "probing" | "waiting" | "allowed" = "unknown";
/** Counts silent probes, so a probe's late result can be dropped. */
let probeRun = 0;
let lock: Lock = { state: "none" };
/** Messages whose sound started but is not confirmed yet. */
const starting = new Set<string>();

function candidate(): boolean {
  if (!enabled || authBlocked || frozen || pageSoundSupport() !== "supported") return false;
  const preference = pageSoundPreference();
  return preference.storage && preference.level !== "off";
}

function reconcile() {
  if (!candidate()) {
    withdraw();
    return;
  }
  if (probe === "allowed") enqueue();
  else if (probe === "unknown") runProbe();
  // waiting: wait for a click, a key or Test sound. probing: wait for its result.
}

function withdraw() {
  // A silent probe still running is dropped; it asks again when the page is a candidate again.
  if (probe === "probing") {
    probeRun += 1;
    probe = "unknown";
  }
  const current = lock;
  lock = { state: "none" };
  if (current.state === "requested") current.abort.abort();
  if (current.state === "held") {
    stopPageSound();
    starting.clear();
    current.release();
  }
  update({ leader: false });
}

function enqueue() {
  if (lock.state !== "none") return;
  const mine: Lock = { state: "requested", abort: new AbortController() };
  lock = mine;
  navigator.locks
    .request(LOCK_NAME, { signal: mine.abort.signal }, () => {
      if (lock !== mine) return undefined;
      // Another page's change reaches this one later through a storage event: read it now.
      // Reading can call reconcile(), which may withdraw this request.
      if (currentPageSoundLevel() === "off" || lock !== mine || !candidate()) {
        if (lock === mine) lock = { state: "none" };
        return undefined;
      }
      return new Promise<void>((resolve) => {
        lock = { state: "held", release: resolve };
        update({ leader: true });
      });
    })
    .catch(() => {
      // AbortError: withdrawn before the grant. Anything else leaves this page without the lock.
      if (lock === mine) lock = { state: "none" };
    });
}

function settleProbe(result: PageSoundResult) {
  if (result === "played") {
    probe = "allowed";
    update({ needsTest: false });
    reconcile();
  } else if (result === "blocked") {
    // Only the browser's refusal asks for Test sound; another error waits for the next gesture.
    probe = "waiting";
    update({ needsTest: true });
  } else if (result === "failed") {
    probe = "waiting";
  }
  // interrupted: Test sound or a later probe started meanwhile, and its result decides.
}

function runProbe() {
  const run = ++probeRun;
  probe = "probing";
  void probePageSound().then((result) => {
    if (run === probeRun && probe === "probing") settleProbe(result);
  });
}

/** A trusted click or key press grants user activation: ask the browser again, once. */
function onInteraction(event: Event) {
  if (probe !== "waiting" || !event.isTrusted || !candidate()) return;
  if (event.type === "keydown") {
    const key = event as KeyboardEvent;
    if (key.repeat || IGNORED_KEYS.has(key.key)) return;
  }
  runProbe();
}
const IGNORED_KEYS = new Set(["Escape", "Shift", "Control", "Alt", "Meta", "CapsLock"]);

function onFreeze() {
  frozen = true;
  reconcile();
}

function onResume() {
  frozen = false;
  reconcile();
}

function soundFor(user: "request" | "message", level: PageSoundLevel): PageSoundKind | null {
  if (user === "request") return level === "off" ? null : "request";
  return level === "all" ? "message" : null;
}

/** A global stream event. Only the page holding the lock plays, at most once per message. */
export function handlePageSoundEvent(event: unknown): void {
  if (lock.state !== "held" || !event || typeof event !== "object") return;
  const user = (event as { user?: unknown }).user;
  if (user !== "request" && user !== "message") return;
  // Read the level only for messages to you: every other global event skips storage.
  const kind = soundFor(user, currentPageSoundLevel());
  const held = lock;
  if (!kind || held.state !== "held") return;
  const { group_id: groupId, id } = event as { group_id?: unknown; id?: unknown };
  const key = pageSoundEventKey(String(groupId || ""), String(id || ""));
  if (!key || starting.has(key) || pageSoundPlayed(key)) return;
  starting.add(key);
  void playPageSound(kind).then((result) => {
    // Withdrawn meanwhile: a late result records nothing, and leaves alone the same message
    // started again after this page took the lock back.
    if (lock !== held || !starting.delete(key)) return;
    if (result === "played") {
      rememberPageSoundPlayed(key);
    } else if (result === "blocked") {
      probe = "waiting";
      update({ needsTest: true });
      withdraw();
    }
  });
}

/** The stream reported auth_required: stop until it opens again. */
export function handlePageSoundAuthRequired(): void {
  authBlocked = true;
  reconcile();
}

export function handlePageSoundStreamOpen(): void {
  if (!authBlocked) return;
  authBlocked = false;
  reconcile();
}

/** Test sound: both sounds in order, or only the request sound for that level. */
export function testPageSound(): void {
  const both = pageSoundPreference().level !== "requests_only";
  void previewPageSound(both).then(settleProbe);
}

/** Called once by the app with whether this page may use sound alerts. */
export function usePageSoundController(allowed: boolean): void {
  useEffect(() => {
    if (!allowed) return;
    enabled = true;
    const unsubscribe = subscribePageSoundPreference(reconcile);
    document.addEventListener("click", onInteraction, true);
    document.addEventListener("keydown", onInteraction, true);
    document.addEventListener("freeze", onFreeze);
    document.addEventListener("resume", onResume);
    reconcile();
    return () => {
      enabled = false;
      unsubscribe();
      document.removeEventListener("click", onInteraction, true);
      document.removeEventListener("keydown", onInteraction, true);
      document.removeEventListener("freeze", onFreeze);
      document.removeEventListener("resume", onResume);
      withdraw();
    };
  }, [allowed]);
}

/** Test seam. */
export function resetPageSoundControllerForTests(): void {
  withdraw();
  enabled = false;
  authBlocked = false;
  frozen = false;
  probe = "unknown";
  probeRun = 0;
  starting.clear();
  runtime = { leader: false, needsTest: false };
}
