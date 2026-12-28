export type HelpChangedBlock =
  | "common"
  | "role:foreman"
  | "role:peer"
  | "voice_secretary"
  | `actor:${string}`;

export type ParsedHelpMarkdown = {
  common: string;
  foreman: string;
  peer: string;
  voiceSecretary: string;
  actorNotes: Record<string, string>;
  extraTaggedBlocks: string[];
};

type TaggedSection = {
  kind: "role" | "actor" | "voice_secretary" | "extra";
  key: string;
  raw: string;
  body: string;
};

// Match the same prefix and Unicode whitespace as cccc-core's is_h2.
const H2_RE = /^##\p{White_Space}/u;
const ROLE_TAG_RE = /^##\s*@role:\s*(\w+)\s*$/i;
const ACTOR_TAG_RE = /^##\s*@actor:\s*(\S+)(?:\s+(.*\S))?\s*$/i;
const PET_TAG_RE = /^##\s*@pet\s*:?\s*$/i;
const VOICE_SECRETARY_TAG_RE = /^##\s*@voice_secretary\s*:?\s*$/i;

function splitSections(markdown: string): string[] {
  const raw = String(markdown || "").replace(/\r\n?/g, "\n");
  if (!raw) return [""];
  const lines = raw.split("\n");
  const sections: string[] = [];
  let current: string[] = [];
  for (const line of lines) {
    if (H2_RE.test(line) && current.length > 0) {
      sections.push(current.join("\n"));
      current = [line];
      continue;
    }
    current.push(line);
  }
  sections.push(current.join("\n"));
  return sections;
}

/** Whether saving this text inside a scoped block would end the block early. */
export function hasSectionBreak(text: string): boolean {
  return String(text || "")
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .some((line) => H2_RE.test(line));
}

/**
 * Trims like `String.trim`, except that an indented first line which would read as a
 * level-2 heading keeps its indentation, so rebuilding the file cannot split the block.
 * Matches `trim_block` in cccc-core.
 */
export function trimBlock(text: string): string {
  const raw = String(text || "");
  const trimmed = raw.trim();
  if (!H2_RE.test(trimmed.split("\n", 1)[0] || "")) return trimmed;
  const end = raw.trimEnd();
  const contentStart = end.length - end.trimStart().length;
  return end.slice(end.lastIndexOf("\n", contentStart - 1) + 1);
}

function parseTaggedSection(section: string): TaggedSection | null {
  const normalized = String(section || "").replace(/\r\n?/g, "\n");
  const lines = normalized.split("\n");
  const header = String(lines[0] || "");
  const roleMatch = header.match(ROLE_TAG_RE);
  if (roleMatch) {
    const role = String(roleMatch[1] || "")
      .trim()
      .toLowerCase();
    const body = trimBlock(lines.slice(1).join("\n"));
    if (role === "foreman" || role === "peer") {
      return { kind: "role", key: `role:${role}`, raw: trimBlock(normalized), body };
    }
    return { kind: "extra", key: `role:${role}`, raw: trimBlock(normalized), body };
  }
  const actorMatch = header.match(ACTOR_TAG_RE);
  if (actorMatch) {
    const actorId = String(actorMatch[1] || "").trim();
    const inlineBody = String(actorMatch[2] || "").trim();
    const bodyLines = lines.slice(1);
    const body = trimBlock([inlineBody, bodyLines.join("\n")].filter(Boolean).join("\n"));
    return {
      kind: actorId ? "actor" : "extra",
      key: actorId ? `actor:${actorId}` : "actor:",
      raw: trimBlock(normalized),
      body,
    };
  }
  if (PET_TAG_RE.test(header)) {
    return {
      kind: "extra",
      key: "legacy:pet",
      raw: trimBlock(normalized),
      body: trimBlock(lines.slice(1).join("\n")),
    };
  }
  if (VOICE_SECRETARY_TAG_RE.test(header)) {
    return {
      kind: "voice_secretary",
      key: "voice_secretary",
      raw: trimBlock(normalized),
      body: trimBlock(lines.slice(1).join("\n")),
    };
  }
  return null;
}

/**
 * A tag may head several blocks. Agents are shown all of them, so none may be dropped. A block
 * written on its tag line can start with a level-2 heading. Further down it is indented, or it
 * would end this block there and reach everyone.
 */
function joinBlocks(earlier: string | undefined, block: string): string {
  if (!earlier || !block) return earlier || block;
  return `${earlier}\n\n${H2_RE.test(block) ? " " : ""}${block}`;
}

export function parseHelpMarkdown(markdown: string): ParsedHelpMarkdown {
  const sections = splitSections(markdown);
  const commonSections: string[] = [];
  // Without a prototype, so an Agent called "constructor" has no notes until it is given some.
  const actorNotes: Record<string, string> = Object.create(null);
  const extraTaggedBlocks: string[] = [];
  let foreman = "";
  let peer = "";
  let voiceSecretary = "";

  for (const section of sections) {
    const raw = trimBlock(section);
    if (!raw) continue;
    const tagged = parseTaggedSection(raw);
    if (!tagged) {
      commonSections.push(raw);
      continue;
    }
    if (tagged.kind === "role") {
      if (tagged.key === "role:foreman") foreman = joinBlocks(foreman, tagged.body);
      else if (tagged.key === "role:peer") peer = joinBlocks(peer, tagged.body);
      else extraTaggedBlocks.push(tagged.raw);
      continue;
    }
    if (tagged.kind === "actor") {
      const actorId = tagged.key.slice("actor:".length);
      if (actorId) actorNotes[actorId] = joinBlocks(actorNotes[actorId], tagged.body);
      else extraTaggedBlocks.push(tagged.raw);
      continue;
    }
    if (tagged.kind === "voice_secretary") {
      voiceSecretary = joinBlocks(voiceSecretary, tagged.body);
      continue;
    }
    extraTaggedBlocks.push(tagged.raw);
  }

  const common = trimBlock(commonSections.join("\n\n"));
  return { common, foreman, peer, voiceSecretary, actorNotes, extraTaggedBlocks };
}

export function buildHelpMarkdown(input: {
  common: string;
  foreman: string;
  peer: string;
  voiceSecretary?: string;
  actorNotes: Record<string, string>;
  actorOrder?: string[];
  extraTaggedBlocks?: string[];
}): string {
  const parts: string[] = [];
  const common = trimBlock(input.common);
  const foreman = trimBlock(input.foreman);
  const peer = trimBlock(input.peer);
  const voiceSecretary = trimBlock(input.voiceSecretary || "");
  const actorNotes = input.actorNotes || {};
  const extraTaggedBlocks = Array.isArray(input.extraTaggedBlocks)
    ? input.extraTaggedBlocks.map(trimBlock).filter(Boolean)
    : [];

  if (common) parts.push(common);
  if (foreman) parts.push(`## @role: foreman\n\n${foreman}`);
  if (peer) parts.push(`## @role: peer\n\n${peer}`);
  if (voiceSecretary) parts.push(`## @voice_secretary\n\n${voiceSecretary}`);

  const seen = new Set<string>();
  const orderedActorIds: string[] = [];
  for (const actorId of Array.isArray(input.actorOrder) ? input.actorOrder : []) {
    const id = String(actorId || "").trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    orderedActorIds.push(id);
  }
  for (const actorId of Object.keys(actorNotes).sort()) {
    if (seen.has(actorId)) continue;
    seen.add(actorId);
    orderedActorIds.push(actorId);
  }
  for (const actorId of orderedActorIds) {
    const body = trimBlock(actorNotes[actorId]);
    if (!body) continue;
    // A legacy note written on its tag line keeps that form; on a line of its own a
    // leading level-2 heading would start a new section.
    if (H2_RE.test(body.split("\n", 1)[0])) parts.push(`## @actor: ${actorId} ${body}`);
    else parts.push(`## @actor: ${actorId}\n\n${body}`);
  }
  parts.push(...extraTaggedBlocks);
  const out = trimBlock(parts.filter(Boolean).join("\n\n"));
  return out ? `${out}\n` : "";
}

export function updateActorHelpNote(
  markdown: string,
  actorId: string,
  note: string,
  actorOrder?: string[],
): string {
  const parsed = parseHelpMarkdown(markdown);
  const aid = String(actorId || "").trim();
  if (aid) parsed.actorNotes[aid] = trimBlock(note);
  if (aid && !parsed.actorNotes[aid]) delete parsed.actorNotes[aid];
  return buildHelpMarkdown({
    common: parsed.common,
    foreman: parsed.foreman,
    peer: parsed.peer,
    voiceSecretary: parsed.voiceSecretary,
    actorNotes: parsed.actorNotes,
    actorOrder,
    extraTaggedBlocks: parsed.extraTaggedBlocks,
  });
}

export function updateVoiceSecretaryHelpNote(
  markdown: string,
  note: string,
  actorOrder?: string[],
): string {
  const parsed = parseHelpMarkdown(markdown);
  return buildHelpMarkdown({
    common: parsed.common,
    foreman: parsed.foreman,
    peer: parsed.peer,
    voiceSecretary: trimBlock(note),
    actorNotes: parsed.actorNotes,
    actorOrder,
    extraTaggedBlocks: parsed.extraTaggedBlocks,
  });
}
