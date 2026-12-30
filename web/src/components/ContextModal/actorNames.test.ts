import { expect, it } from "vite-plus/test";
import { CHAT_RESERVED_NAMES, memberDisplayNames } from "../../utils/memberDisplayNames";
import { actorNameFrom } from "./actorNames";

it("names a member in the task panel exactly as the chat does", () => {
  const actors = [
    { id: "c", title: "Chet" },
    { id: "a", title: "Reviewer" },
    { id: "b", title: "reviewer" },
    { id: "x", title: "lead" },
    { id: "lead", title: "" },
    { id: "peer1", title: "帮手一" },
  ];
  const chat = memberDisplayNames(actors, [...CHAT_RESERVED_NAMES]);
  const panel = actorNameFrom(chat);
  for (const actor of actors) expect(panel(actor.id)).toBe(chat.get(actor.id));
  expect(panel("peer1")).toBe("帮手一");
  // Someone a task still names after leaving the Group.
  expect(panel("gone")).toBe("gone");
});
