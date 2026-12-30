import { expect, it } from "vite-plus/test";
import { composerDefaultRecipient } from "./composerDefaultRecipient";

const ordinary = {
  ordinaryMessage: true,
  requestReply: false,
  hasMembers: true,
  hasRecipients: false,
};

it("names who gets a message nobody was chosen for", () => {
  expect(composerDefaultRecipient({ ...ordinary, defaultSendTo: "foreman" })).toBe("@foreman");
  expect(composerDefaultRecipient({ ...ordinary, defaultSendTo: "broadcast" })).toBe("@all");
});

it("names the foreman for a message that asks for a reply, also in a broadcast Group", () => {
  const asking = { ...ordinary, requestReply: true };
  expect(composerDefaultRecipient({ ...asking, defaultSendTo: "broadcast" })).toBe("@foreman");
  expect(composerDefaultRecipient({ ...asking, defaultSendTo: "foreman" })).toBe("@foreman");
  expect(composerDefaultRecipient({ ...asking, defaultSendTo: undefined })).toBeNull();
});

it.each([
  ["the settings have not arrived", { defaultSendTo: undefined }],
  ["it is a reply or goes to another Group", { ordinaryMessage: false }],
  ["the Group has no members", { hasMembers: false }],
  ["someone is already chosen", { hasRecipients: true }],
])("names nobody when %s", (_name, change) => {
  expect(
    composerDefaultRecipient({ ...ordinary, defaultSendTo: "broadcast", ...change }),
  ).toBeNull();
});
