import { expect, it } from "vite-plus/test";
import type { Actor } from "../../types";
import { buildRuntimeDockItems } from "./runtimeDockItems";

it("names a running member by its process, and a stopped one by what is saved", () => {
  const saved = { id: "a", runtime: "web_model", effective_runtime: "claude" };
  const [running, stopped] = buildRuntimeDockItems({
    actors: [
      { ...saved, running: true, web_model_queued_count: 3 },
      { ...saved, id: "b", running: false, web_model_queued_count: 3 },
    ] as Actor[],
    liveWorkCards: [],
  });
  expect(running.runtime).toBe("claude");
  // A queue for the browser belongs to a member that is using the browser now.
  expect(running.webModelQueuedCount).toBe(0);
  expect(stopped.runtime).toBe("web_model");
  expect(stopped.webModelQueuedCount).toBe(3);
});
