// Plays the page sounds through one audio element, so sounds never overlap: a new one cuts the
// previous. The sounds are synthesized here as small WAV files when first needed, so the
// repository carries no audio files. Both are short beeps on the note C6: a message waiting for
// your reply or decision plays four, one for each C of CCCC; any other message to you plays two.

export type PageSoundKind = "request" | "message";
type Clip = PageSoundKind | "preview" | "silence";
/**
 * played: the browser started playback. blocked: the browser refused to start sound without a
 * user gesture (NotAllowedError). interrupted: this page stopped it first (a later sound, a stop,
 * an unload). failed: any other error.
 */
export type PageSoundResult = "played" | "blocked" | "interrupted" | "failed";

const RATE = 22050;
const C6 = 1046.5;
// About -17 dBFS RMS over the loudest 100 ms, with peaks near -7 dBFS.
const AMPLITUDE = 0.37;
const REQUEST_BEEPS = 4;
const MESSAGE_BEEPS = 2;

/** Beeps of 70 ms with 50 ms of silence between them. */
function tone(beeps: number): Float32Array {
  const length = Math.round(0.07 * RATE);
  const gap = Math.round(0.05 * RATE);
  const samples = new Float32Array(beeps * length + (beeps - 1) * gap);
  const attack = 0.004 * RATE;
  const release = 0.018 * RATE;
  const decay = 0.08 * RATE;
  // The overtones fade faster than the fundamental, so each beep starts bright and ends pure.
  const fade = 0.025 * RATE;
  for (let beep = 0; beep < beeps; beep += 1) {
    const offset = beep * (length + gap);
    for (let i = 0; i < length; i += 1) {
      // A short attack, a decay, and the last 18 ms easing out to silence.
      const end = length - i;
      const ease = end < release ? 0.5 - 0.5 * Math.cos((Math.PI * end) / release) : 1;
      const level = Math.min(1, i / attack) * ease * Math.exp(-i / decay);
      const phase = (2 * Math.PI * C6 * i) / RATE;
      const overtones =
        0.45 * Math.sin(2 * phase) + 0.25 * Math.sin(3 * phase) + 0.12 * Math.sin(4 * phase);
      samples[offset + i] = AMPLITUDE * level * (Math.sin(phase) + Math.exp(-i / fade) * overtones);
    }
  }
  return samples;
}

function join(...parts: Float32Array[]): Float32Array {
  const samples = new Float32Array(parts.reduce((sum, part) => sum + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    samples.set(part, offset);
    offset += part.length;
  }
  return samples;
}

function samplesFor(clip: Clip): Float32Array {
  switch (clip) {
    case "request":
      return tone(REQUEST_BEEPS);
    case "message":
      return tone(MESSAGE_BEEPS);
    case "preview":
      // Both sounds in the order the setting names them, as one clip, so one play() fixes the order.
      return join(
        tone(REQUEST_BEEPS),
        new Float32Array(Math.round(0.4 * RATE)),
        tone(MESSAGE_BEEPS),
      );
    case "silence":
      // About 0.1 s of zeros at full volume: playing it tells whether the browser lets this page
      // start sound now, without a sound anyone hears. Volume 0 would not tell: Firefox lets
      // silent media autoplay.
      return new Float32Array(Math.round(0.1 * RATE));
  }
}

/** 16-bit mono PCM WAV as a data URL. */
export function wavDataUrl(samples: Float32Array): string {
  const bytes = new Uint8Array(44 + samples.length * 2);
  const view = new DataView(bytes.buffer);
  const text = (at: number, value: string) => {
    for (let i = 0; i < value.length; i += 1) view.setUint8(at + i, value.charCodeAt(i));
  };
  text(0, "RIFF");
  view.setUint32(4, 36 + samples.length * 2, true);
  text(8, "WAVE");
  text(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, RATE, true);
  view.setUint32(28, RATE * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  text(36, "data");
  view.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i += 1) {
    const value = Math.max(-1, Math.min(1, samples[i]));
    view.setInt16(44 + i * 2, value < 0 ? value * 0x8000 : value * 0x7fff, true);
  }
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return "data:audio/wav;base64," + btoa(binary);
}

const clips = new Map<Clip, string>();
function source(clip: Clip): string {
  let url = clips.get(clip);
  if (!url) {
    url = wavDataUrl(samplesFor(clip));
    clips.set(clip, url);
  }
  return url;
}

let element: HTMLAudioElement | null = null;
let generation = 0;

function audio(): HTMLAudioElement {
  element ??= new Audio();
  return element;
}

function classify(error: unknown): PageSoundResult {
  const name = (error as { name?: unknown } | null)?.name;
  if (name === "NotAllowedError") return "blocked";
  if (name === "AbortError") return "interrupted";
  return "failed";
}

function start(clip: Clip): { run: number; result: Promise<PageSoundResult> } {
  const run = ++generation;
  const media = audio();
  media.pause();
  media.muted = false;
  media.volume = 1;
  const src = source(clip);
  if (media.src !== src) media.src = src;
  media.currentTime = 0;
  let playing: Promise<void> | undefined;
  try {
    playing = media.play();
  } catch (error) {
    return { run, result: Promise.resolve(classify(error)) };
  }
  const result = Promise.resolve(playing).then(
    (): PageSoundResult => (run === generation ? "played" : "interrupted"),
    (error: unknown): PageSoundResult => (run === generation ? classify(error) : "interrupted"),
  );
  return { run, result };
}

/** Plays the sound for one message; a later sound cuts it. */
export function playPageSound(kind: PageSoundKind): Promise<PageSoundResult> {
  return start(kind).result;
}

/** The Test sound button: both sounds in order, or only the request sound. */
export function previewPageSound(both: boolean): Promise<PageSoundResult> {
  return start(both ? "preview" : "request").result;
}

/**
 * Asks whether the browser lets this page start sound now, by starting the silent clip and
 * pausing it once it plays. A result that arrives after a later sound started reports
 * "interrupted" and leaves that sound alone.
 */
export function probePageSound(): Promise<PageSoundResult> {
  const { run, result } = start("silence");
  return result.then((value) => {
    if (value === "played" && run === generation) audio().pause();
    return value;
  });
}

/** Stops any sound; results still pending report "interrupted". */
export function stopPageSound(): void {
  generation += 1;
  element?.pause();
}

/** Test seam. */
export function resetPageSoundPlayerForTests(): void {
  element = null;
  generation = 0;
  clips.clear();
}
