import { expect, it } from "vite-plus/test";
import { CHAT_RESERVED_NAMES, memberDisplayNames } from "./memberDisplayNames";

it("keeps ordinary names and only qualifies duplicate or reserved names", () => {
  const names = memberDisplayNames(
    [
      { id: "a", title: "Review" },
      { id: "b", title: "review" },
      { id: "c", title: "Writer" },
      { id: "d", title: "@all" },
    ],
    CHAT_RESERVED_NAMES,
  );
  expect([...names.values()]).toEqual(["Review · a", "review · b", "Writer", "@all · d"]);
});

it("distinguishes literal titles from generated labels even along a chain", () => {
  const members = [
    { id: "c", title: "Review · b · a" },
    { id: "a", title: "Review · b" },
    { id: "b", title: "Review" },
    { id: "d", title: "Review" },
    { id: "chet" },
    { id: "e", title: "ID chet" },
    { id: "f", title: "@all" },
    { id: "g", title: "@all · f" },
    { id: "w", title: "Writer" },
  ];
  const names = memberDisplayNames(members, CHAT_RESERVED_NAMES);
  expect([...names.values()]).toEqual([
    "Review · b · a · c",
    "Review · b · a",
    "Review · b",
    "Review · d",
    "ID chet",
    "ID chet · e",
    "@all · f",
    "@all · f · g",
    "Writer",
  ]);
  expect(memberDisplayNames([...members].reverse(), CHAT_RESERVED_NAMES)).toEqual(names);
});
