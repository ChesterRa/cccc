// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import {
  playPageSound,
  previewPageSound,
  probePageSound,
  resetPageSoundPlayerForTests,
  stopPageSound,
  wavDataUrl,
} from "./player";

type Pending = { resolve: () => void; reject: (error: unknown) => void };

class FakeAudio {
  static instances: FakeAudio[] = [];
  src = "";
  muted = true;
  volume = 0;
  currentTime = 5;
  pending: Pending[] = [];
  pause = vi.fn();
  play = vi.fn(
    () =>
      new Promise<void>((resolve, reject) => {
        this.pending.push({ resolve, reject });
      }),
  );
  constructor() {
    FakeAudio.instances.push(this);
  }
}

const named = (name: string) => Object.assign(new Error(name), { name });
const media = () => FakeAudio.instances[0];

beforeEach(() => {
  FakeAudio.instances = [];
  vi.stubGlobal("Audio", FakeAudio);
  resetPageSoundPlayerForTests();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

it("writes 16-bit mono PCM WAV data", () => {
  const url = wavDataUrl(new Float32Array([0, 1, -1, 2]));
  const bytes = Uint8Array.from(atob(url.slice("data:audio/wav;base64,".length)), (c) =>
    c.charCodeAt(0),
  );
  const view = new DataView(bytes.buffer);
  const text = (at: number) => String.fromCharCode(...bytes.subarray(at, at + 4));
  expect([text(0), text(8), text(12), text(36)]).toEqual(["RIFF", "WAVE", "fmt ", "data"]);
  expect(view.getUint16(20, true)).toBe(1); // PCM
  expect(view.getUint16(22, true)).toBe(1); // mono
  expect(view.getUint32(24, true)).toBe(22050);
  expect(view.getUint16(34, true)).toBe(16);
  expect(view.getUint32(40, true)).toBe(8);
  expect([0, 1, 2, 3].map((i) => view.getInt16(44 + i * 2, true))).toEqual([
    0, 32767, -32768, 32767,
  ]);
});

it("plays from the start at full volume and reports the outcome", async () => {
  const played = playPageSound("request");
  expect(media().muted).toBe(false);
  expect(media().volume).toBe(1);
  expect(media().currentTime).toBe(0);
  media().pending[0].resolve();
  await expect(played).resolves.toBe("played");

  const blocked = playPageSound("message");
  media().pending[1].reject(named("NotAllowedError"));
  await expect(blocked).resolves.toBe("blocked");

  const aborted = playPageSound("message");
  media().pending[2].reject(named("AbortError"));
  await expect(aborted).resolves.toBe("interrupted");

  const failed = playPageSound("message");
  media().pending[3].reject(named("NotSupportedError"));
  await expect(failed).resolves.toBe("failed");
  expect(FakeAudio.instances).toHaveLength(1);
});

it("lets a later sound cut an earlier one", async () => {
  const first = playPageSound("message");
  const second = playPageSound("request");
  // The earlier play() can still resolve after the cut.
  media().pending[0].resolve();
  media().pending[1].resolve();
  await expect(first).resolves.toBe("interrupted");
  await expect(second).resolves.toBe("played");

  const third = playPageSound("message");
  stopPageSound();
  media().pending[2].resolve();
  await expect(third).resolves.toBe("interrupted");
});

it("uses a different sound for requests and ordinary messages", () => {
  void playPageSound("request");
  const request = media().src;
  void playPageSound("message");
  const message = media().src;
  void previewPageSound(false);
  const requestPreview = media().src;
  void previewPageSound(true);
  const both = media().src;
  expect(request).toMatch(/^data:audio\/wav;base64,/);
  expect(message).not.toBe(request);
  expect(requestPreview).toBe(request);
  // Both sounds and a pause in one clip.
  expect(both.length).toBeGreaterThan(request.length + message.length - 100);
});

it("plays four equal beeps for a request and two for a message", () => {
  const beeps = (url: string) => {
    const bytes = Uint8Array.from(atob(url.slice(url.indexOf(",") + 1)), (c) => c.charCodeAt(0));
    const view = new DataView(bytes.buffer);
    const samples = Array.from({ length: (bytes.length - 44) / 2 }, (_, i) =>
      view.getInt16(44 + i * 2, true),
    );
    // Runs of 10 ms frames with sound, each with its share of zero crossings as its pitch.
    const frame = 220;
    const runs: number[][] = [];
    let current: number[] | null = null;
    for (let at = 0; at + frame <= samples.length; at += frame) {
      const part = samples.slice(at, at + frame);
      if (Math.max(...part.map(Math.abs)) > 1000) {
        current ??= [];
        current.push(...part);
      } else if (current) {
        runs.push(current);
        current = null;
      }
    }
    if (current) runs.push(current);
    const crossings = (run: number[]) =>
      run.filter((value, i) => i > 0 && run[i - 1] < 0 !== value < 0).length;
    return runs.map((run) => crossings(run) / run.length);
  };
  void playPageSound("request");
  const request = beeps(media().src);
  void playPageSound("message");
  const message = beeps(media().src);
  expect(request).toHaveLength(4);
  expect(message).toHaveLength(2);
  // Every beep has the same pitch.
  for (const pitch of [...request, ...message]) {
    expect(Math.abs(pitch - request[0])).toBeLessThan(0.1 * request[0]);
  }
});

it("pauses the silent probe once it plays, but not a sound started after it", async () => {
  const probe = probePageSound();
  media().pending[0].resolve();
  await expect(probe).resolves.toBe("played");
  const pausesAfterProbe = media().pause.mock.calls.length;
  expect(pausesAfterProbe).toBeGreaterThan(1); // the pause before play, then the probe's own

  const late = probePageSound();
  const test = previewPageSound(true);
  const pausesBeforeResults = media().pause.mock.calls.length;
  media().pending[1].resolve();
  media().pending[2].resolve();
  await expect(late).resolves.toBe("interrupted");
  await expect(test).resolves.toBe("played");
  expect(media().pause.mock.calls.length).toBe(pausesBeforeResults);
});
