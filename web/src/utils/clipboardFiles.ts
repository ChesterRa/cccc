/**
 * The files in a paste, as the browser gives them: clipboard items first, then the file list
 * some browsers fill instead. Text-only pastes give none, so callers leave those to the text box.
 */
export function clipboardFileList(data: DataTransfer | null | undefined): File[] {
  if (!data) return [];
  const files: File[] = [];
  try {
    for (const item of Array.from(data.items || [])) {
      if (!item || item.kind !== "file") continue;
      const file = item.getAsFile();
      if (file) files.push(file);
    }
  } catch {
    // Some browsers refuse item access; the file list below still covers them.
  }
  if (files.length === 0) {
    try {
      files.push(...Array.from(data.files || []));
    } catch {
      // Nothing readable in this paste.
    }
  }
  return files;
}

/**
 * The composer's view of a paste: the same files, each name, size and type once, as the
 * composer has always taken them.
 */
export function clipboardFiles(data: DataTransfer | null | undefined): File[] {
  const files = clipboardFileList(data);
  const seen = new Set<string>();
  return files.filter((file) => {
    const key = `${file.name}:${file.size}:${file.type}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/**
 * `existing` with each file of `added` that it does not hold yet, compared by name, size and
 * modification time: pasting or dropping the same file twice lists it once.
 */
export function appendUniqueFiles(existing: readonly File[], added: readonly File[]): File[] {
  const keyOf = (file: File) => `${file.name}:${file.size}:${file.lastModified}`;
  const seen = new Set(existing.map(keyOf));
  const next = existing.slice();
  for (const file of added) {
    const key = keyOf(file);
    if (seen.has(key)) continue;
    seen.add(key);
    next.push(file);
  }
  return next;
}
