import viewableFiles from "./viewable-files.json" with { type: "json" };

export function canViewFile(name: string) {
  const dot = name.lastIndexOf(".");
  return dot > 0 && viewableFiles.includes(name.slice(dot + 1).toLowerCase());
}

export function splitFileName(name: string): [string, string] {
  const dot = name.match(/\.tar\.(gz|bz2|xz|zst)$/i)?.index ?? name.lastIndexOf(".");
  return dot > 0 && dot < name.length - 1 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
}

export function decimalSize(value: number): string {
  if (value < 1000) return value + " B";
  if (value < 1_000_000) return (value / 1000).toFixed(1) + " KB";
  if (value < 1_000_000_000) return (value / 1_000_000).toFixed(1) + " MB";
  return (value / 1_000_000_000).toFixed(1) + " GB";
}

export function fileMark(name: string) {
  const ext = splitFileName(name)[1].slice(1).toLowerCase();
  if (/^(docx?|docm|dotx?|odt|pages)$/.test(ext)) return ["word", "W"];
  if (/^(xlsx?|xlsm|csv|tsv|ods|numbers)$/.test(ext)) return ["sheet", "X"];
  if (/^(pptx?|pptm|ppsx?|odp|key)$/.test(ext)) return ["slides", "P"];
  if (ext === "pdf") return ["pdf", "PDF"];
  if (/^(zip|7z|rar|tar|(tar\.)?(gz|bz2|xz|zst))$/.test(ext)) return ["archive", ""];
  if (/^(mp3|wav|flac|aac|m4a|ogg|wma|opus)$/.test(ext)) return ["audio", ""];
  if (/^(js|ts|json|html|css|py|rs|c|cpp|java|go|xml|php|sql|tsx|jsx)$/.test(ext)) return ["code", ""];
  if (/^(txt|rtf|md|log|epub)$/.test(ext)) return ["text", ""];
  if (/^(psd|ai|fig|sketch|indd|blend)$/.test(ext)) return ["design", ext === "blend" ? "3D" : ext === "sketch" ? "SK" : ext.toUpperCase()];
  return ["other", ext.length <= 3 && /^[a-z\d]+$/i.test(ext) ? ext.toUpperCase() : ""];
}
