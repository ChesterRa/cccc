import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { applyOutputDevice, captureMicrophone } from "./codexVoiceMedia";
import { failureCode } from "./codexVoiceProtocol";

describe("Voice output device selection", () => {
  it("restores the system default on an audio element reused by the next call", async () => {
    let sink = "";
    const setSinkId = vi.fn(async (id: string) => {
      sink = id;
    });
    const audio = { setSinkId } as unknown as HTMLAudioElement;
    await applyOutputDevice(audio, "headset");
    expect(sink).toBe("headset");
    await applyOutputDevice(audio, "");
    expect(sink).toBe("");
    expect(setSinkId.mock.calls).toEqual([["headset"], [""]]);
  });

  it("allows browsers without selection support and reports a failed selection", async () => {
    await expect(applyOutputDevice({} as HTMLAudioElement, "")).resolves.toBeUndefined();
    const audio = {
      setSinkId: async () => {
        throw new Error("device removed");
      },
    } as unknown as HTMLAudioElement;
    await expect(applyOutputDevice(audio, "headset")).rejects.toMatchObject({
      code: "speaker_unavailable",
    });
  });
});

describe("Voice microphone capture", () => {
  afterEach(() => vi.unstubAllGlobals());

  function refuse(name: string) {
    const getUserMedia = vi.fn(
      async (_constraints: MediaStreamConstraints): Promise<MediaStream> => {
        throw new DOMException("refused", name);
      },
    );
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia } });
    return getUserMedia;
  }

  const code = (inputDeviceId: string) => captureMicrophone(inputDeviceId).catch(failureCode);

  it("says no microphone was found when none was chosen and none exists", async () => {
    const getUserMedia = refuse("NotFoundError");
    expect(await code("")).toBe("microphone_not_found");
    expect(getUserMedia.mock.calls[0]?.[0]).not.toHaveProperty("audio.deviceId");
  });

  it("points to settings only when a chosen microphone is missing", async () => {
    const getUserMedia = refuse("NotFoundError");
    expect(await code("usb-mic")).toBe("microphone_unavailable");
    expect(getUserMedia.mock.calls[0]?.[0]).toHaveProperty("audio.deviceId", { exact: "usb-mic" });
    refuse("OverconstrainedError");
    expect(await code("usb-mic")).toBe("microphone_unavailable");
  });

  it("keeps a refused permission and a busy device as they were", async () => {
    refuse("NotAllowedError");
    expect(await code("")).toBe("microphone_permission_denied");
    refuse("NotReadableError");
    expect(await code("")).toBe("microphone_failed");
    // Nothing was chosen, so a constraint that matched no device is not a missing microphone.
    refuse("OverconstrainedError");
    expect(await code("")).toBe("microphone_failed");
  });
});
