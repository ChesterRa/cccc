import { beforeEach, expect, it } from "vite-plus/test";
import { useComposerStore } from "../../stores/useComposerStore";
import { addressComposerToMember } from "./askAssignee";

const empty = {
  activeGroupId: "g1",
  destGroupId: "g1",
  toText: "",
  composerText: "",
  composerFiles: [],
  replyTarget: null,
  quotedPresentationRef: null,
  quotedVoiceDocumentRef: null,
};

beforeEach(() => useComposerStore.setState(empty));

it("addresses an empty composer to the member, in the member's own Group", () => {
  addressComposerToMember("g1", "peer");
  expect(useComposerStore.getState()).toMatchObject({ destGroupId: "g1", toText: "peer" });

  // An empty composer left aimed at another Group comes back: the member belongs to this one.
  useComposerStore.setState({ ...empty, destGroupId: "g2", toText: "" });
  addressComposerToMember("g1", "peer");
  expect(useComposerStore.getState()).toMatchObject({ destGroupId: "g1", toText: "peer" });
});

it("leaves a draft and its recipients alone, and a composer of another Group", () => {
  useComposerStore.setState({ ...empty, composerText: "half a note", toText: "@all" });
  addressComposerToMember("g1", "peer");
  expect(useComposerStore.getState()).toMatchObject({
    destGroupId: "g1",
    toText: "@all",
    composerText: "half a note",
  });

  useComposerStore.setState({ ...empty, destGroupId: "g2", composerText: "for g2", toText: "x" });
  addressComposerToMember("g1", "peer");
  expect(useComposerStore.getState()).toMatchObject({ destGroupId: "g2", toText: "x" });

  useComposerStore.setState({ ...empty, activeGroupId: "g0", destGroupId: "g0" });
  addressComposerToMember("g1", "peer");
  expect(useComposerStore.getState()).toMatchObject({ destGroupId: "g0", toText: "" });
});
