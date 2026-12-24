// Names for the narrator's voices.
const ACCENTS: Readonly<Record<string, string>> = { a: "American", b: "British" };

/**
 * Kokoro calls its voices like `bm_george`: accent, woman or man, name. It has other languages and
 * older versions too, which would read English badly, so those are left out. Names in any other
 * shape are another server's, and shown as they are.
 */
export function voiceChoices(voices: readonly string[], chosen: string | null): { id: string; label: string }[] {
  const all = chosen === null || voices.includes(chosen) ? voices : [...voices, chosen];
  return all
    .flatMap((id) => {
      const parts = /^([a-z])([fm])_([a-z0-9_]+)$/.exec(id);
      if (parts === null) return [{ id, label: id }];
      const [, accent = "", who, name = ""] = parts;
      const from = ACCENTS[accent];
      if ((from === undefined || /^v0|_/.test(name)) && id !== chosen) return [];
      const label = `${name.charAt(0).toUpperCase()}${name.slice(1)} (${from ?? "other"} ${who === "f" ? "woman" : "man"})`;
      return [{ id, label }];
    })
    .sort((a, b) => a.label.localeCompare(b.label));
}
