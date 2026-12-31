/**
 * What a paste or a drop hands over. A folder arrives as an item whose entry is a directory and
 * whose file nobody can read, so it is named apart and never returned as a file. Only an item
 * the browser itself calls a directory counts: a file that shares a folder's name stays.
 *
 * With no folder among them the files come from where they always did: a paste from its items,
 * then the file list some browsers fill instead; a drop from its file list. With a folder they
 * come from the items, each read on its own, so one unreadable item costs no other file.
 */
export function transferFiles(
  data: DataTransfer | null | undefined,
  from: "paste" | "drop" = "paste",
): { files: File[]; folders: string[] } {
  const fromItems: File[] = [];
  const folders: string[] = [];
  if (!data) return { files: fromItems, folders };
  try {
    for (const item of Array.from(data.items || [])) {
      if (!item || item.kind !== "file") continue;
      let entry: FileSystemEntry | null = null;
      try {
        entry = item.webkitGetAsEntry?.() ?? null;
      } catch {
        // Without an entry nothing is known to be a folder.
      }
      if (entry?.isDirectory) {
        folders.push(entry.name);
        continue;
      }
      try {
        const file = item.getAsFile();
        if (file) fromItems.push(file);
      } catch {
        // This item alone could not be read.
      }
    }
  } catch {
    // Some browsers refuse item access; the file list below still covers them.
  }
  if (folders.length > 0) return { files: fromItems, folders };
  let list: File[] = [];
  try {
    list = Array.from(data.files || []);
  } catch {
    // Nothing readable in the list.
  }
  const [first, second] = from === "drop" ? [list, fromItems] : [fromItems, list];
  return { files: first.length > 0 ? first : second, folders };
}

/**
 * The composer's view of a paste: the same files, each name, size and type once, as the
 * composer has always taken them, with the names of any folders that were set aside.
 */
export function clipboardTransfer(data: DataTransfer | null | undefined): {
  files: File[];
  folders: string[];
} {
  const { files, folders } = transferFiles(data);
  return { files: uniqueFiles(files), folders };
}

function uniqueFiles(files: File[]): File[] {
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
