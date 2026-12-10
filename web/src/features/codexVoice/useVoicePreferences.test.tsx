// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { fetchVoicePreferences, saveVoicePreferences } from "../../services/api/codexVoice";
import { useVoicePreferenceRevision } from "../../stores/useVoicePreferenceRevision";
import { useVoicePreferences } from "./useVoicePreferences";

vi.mock("../../services/api/codexVoice", () => ({
  fetchVoicePreferences: vi.fn(),
  saveVoicePreferences: vi.fn(),
}));
(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;
afterEach(() => {
  document.body.innerHTML = "";
  vi.mocked(fetchVoicePreferences).mockReset();
  vi.mocked(saveVoicePreferences).mockReset();
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

async function mountPreferences() {
  let view: ReturnType<typeof useVoicePreferences> | undefined;
  function Fixture() {
    view = useVoicePreferences(true);
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  await act(async () => root.render(<Fixture />));
  return { view: () => view!, unmount: () => act(async () => root.unmount()) };
}

const preferences = (revision: number) => ({
  ok: true as const,
  result: { preferences: { revision, groups: {}, chet_enabled: true, suppress_viewed: false } },
});

it("reads the preferences again when the host announces a newer revision", async () => {
  useVoicePreferenceRevision.setState({ latest: -1 });
  vi.mocked(fetchVoicePreferences).mockResolvedValue(preferences(1) as never);
  let shown: number | undefined;
  function Fixture() {
    shown = useVoicePreferences(true).value?.revision;
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  await act(async () => root.render(<Fixture />));
  expect(shown).toBe(1);
  expect(fetchVoicePreferences).toHaveBeenCalledTimes(1);
  // An announcement the view already has is not a reason to read again.
  await act(async () => useVoicePreferenceRevision.getState().announce(1));
  expect(fetchVoicePreferences).toHaveBeenCalledTimes(1);
  vi.mocked(fetchVoicePreferences).mockResolvedValue(preferences(2) as never);
  await act(async () => useVoicePreferenceRevision.getState().announce(2));
  expect(fetchVoicePreferences).toHaveBeenCalledTimes(2);
  expect(shown).toBe(2);
  await act(async () => root.unmount());
});

it("catches up with every newer revision, whichever read lands first", async () => {
  for (const order of ["older first", "newer first"] as const) {
    useVoicePreferenceRevision.setState({ latest: -1 });
    vi.mocked(fetchVoicePreferences).mockResolvedValueOnce(preferences(9) as never);
    const shown = await mountPreferences();
    expect(shown.view().value?.revision).toBe(9);
    const ten = deferred<unknown>();
    const eleven = deferred<unknown>();
    vi.mocked(fetchVoicePreferences)
      .mockReturnValueOnce(ten.promise as never)
      .mockReturnValueOnce(eleven.promise as never);
    // A second announcement while the first read is still out reads again.
    await act(async () => useVoicePreferenceRevision.getState().announce(10));
    await act(async () => useVoicePreferenceRevision.getState().announce(11));
    expect(fetchVoicePreferences).toHaveBeenCalledTimes(3);
    const answers =
      order === "older first"
        ? [() => ten.resolve(preferences(10)), () => eleven.resolve(preferences(11))]
        : [() => eleven.resolve(preferences(11)), () => ten.resolve(preferences(10))];
    for (const answer of answers) await act(async () => answer());
    expect(shown.view().value?.revision).toBe(11);
    await shown.unmount();
    vi.mocked(fetchVoicePreferences).mockReset();
  }
});

it("never lets a late save answer cover a newer revision", async () => {
  useVoicePreferenceRevision.setState({ latest: -1 });
  vi.mocked(fetchVoicePreferences).mockResolvedValueOnce(preferences(9) as never);
  const shown = await mountPreferences();
  const saved = deferred<unknown>();
  vi.mocked(saveVoicePreferences).mockReturnValueOnce(saved.promise as never);
  let saving!: Promise<void>;
  await act(async () => {
    saving = shown.view().change({ suppress_viewed: true });
  });
  // The host opens a source meanwhile; its newer revision is read first.
  vi.mocked(fetchVoicePreferences).mockResolvedValueOnce(preferences(11) as never);
  await act(async () => useVoicePreferenceRevision.getState().announce(11));
  expect(shown.view().value?.revision).toBe(11);
  await act(async () => {
    saved.resolve(preferences(10));
    await saving;
  });
  expect(shown.view().value?.revision).toBe(11);
  await shown.unmount();
});
