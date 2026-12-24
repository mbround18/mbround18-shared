// What the page keeps between visits. Private windows may refuse; then it just isn't kept.

export function load<T>(key: string, valid: (value: unknown) => value is T): T | null {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(key) ?? "null");
    return valid(saved) ? saved : null;
  } catch {
    return null;
  }
}

export function save(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // See above.
  }
}
