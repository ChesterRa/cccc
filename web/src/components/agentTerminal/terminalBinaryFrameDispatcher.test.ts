import { describe, expect, it, vi } from "vite-plus/test";

import {
  dispatchTerminalBinaryFrame,
  type TerminalBinaryFrameHandlers,
} from "./terminalBinaryFrameDispatcher";
import {
  TERMINAL_FRAME_ATTACH,
  TERMINAL_FRAME_INPUT_ACK,
  TERMINAL_FRAME_RESIZE,
  TERMINAL_FRAME_SNAPSHOT,
  TERMINAL_FRAME_WRITABLE,
} from "../../utils/terminalConnection";

function frame(opcode: number, payload: string | Uint8Array): ArrayBuffer {
  const body = typeof payload === "string" ? new TextEncoder().encode(payload) : payload;
  const data = new Uint8Array(body.length + 1);
  data[0] = opcode;
  data.set(body, 1);
  return data.buffer;
}

function handlers(): TerminalBinaryFrameHandlers {
  return {
    onOutput: vi.fn(),
    onSnapshot: vi.fn(),
    onAttach: vi.fn(),
    onInputError: vi.fn(),
    onWritable: vi.fn(),
    onCollaboration: vi.fn(),
    onLegacyOutput: vi.fn(),
    onSize: vi.fn(),
  };
}

describe("terminal binary frame dispatcher", () => {
  it("passes a Group terminal's collaboration state with the writability check", () => {
    const target = handlers();
    const collaboration = { rev: 3, invited: { kind: "chet" } };
    dispatchTerminalBinaryFrame(
      frame(TERMINAL_FRAME_WRITABLE, JSON.stringify({ terminal_writable: true, collaboration })),
      target,
    );
    expect(target.onWritable).toHaveBeenCalledWith(true);
    expect(target.onCollaboration).toHaveBeenCalledWith(collaboration);

    const plain = handlers();
    dispatchTerminalBinaryFrame(
      frame(TERMINAL_FRAME_WRITABLE, JSON.stringify({ terminal_writable: false })),
      plain,
    );
    dispatchTerminalBinaryFrame(
      frame(
        TERMINAL_FRAME_WRITABLE,
        JSON.stringify({ terminal_writable: true, collaboration: [] }),
      ),
      plain,
    );
    expect(plain.onWritable).toHaveBeenCalledTimes(2);
    expect(plain.onCollaboration).not.toHaveBeenCalled();
  });

  it("keeps snapshot bytes separate from raw PTY output", () => {
    const target = handlers();
    dispatchTerminalBinaryFrame(frame(TERMINAL_FRAME_SNAPSHOT, new Uint8Array([1, 2])), target);
    expect(target.onSnapshot).toHaveBeenCalledWith(new Uint8Array([1, 2]));
    expect(target.onOutput).not.toHaveBeenCalled();
  });

  it("decodes attach metadata and input errors", () => {
    const target = handlers();
    dispatchTerminalBinaryFrame(frame(TERMINAL_FRAME_ATTACH, '{"replay_cursor":42}'), target);
    dispatchTerminalBinaryFrame(
      frame(TERMINAL_FRAME_INPUT_ACK, '{"ok":false,"error":{"message":"denied"}}'),
      target,
    );
    expect(target.onAttach).toHaveBeenCalledWith({ replay_cursor: 42 });
    expect(target.onInputError).toHaveBeenCalledWith("denied");
  });

  it("reports the PTY size the server sends and drops sizes no terminal can show", () => {
    const target = handlers();
    dispatchTerminalBinaryFrame(frame(TERMINAL_FRAME_RESIZE, '{"cols":132,"rows":40}'), target);
    dispatchTerminalBinaryFrame(frame(TERMINAL_FRAME_RESIZE, '{"cols":0,"rows":40}'), target);
    dispatchTerminalBinaryFrame(frame(TERMINAL_FRAME_RESIZE, "not json"), target);
    expect(target.onSize).toHaveBeenCalledTimes(1);
    expect(target.onSize).toHaveBeenCalledWith({ cols: 132, rows: 40 });
    expect(target.onOutput).not.toHaveBeenCalled();
    expect(target.onLegacyOutput).not.toHaveBeenCalled();
  });
});
