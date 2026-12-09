/** Pieces of the page a record is made from: the clicked control and a thrown error. */
import { scrubText } from "./scrub";

/** The parts of an element `describeControl` reads. Real DOM elements have all of them. */
interface ElementLike {
  tagName?: string;
  textContent?: string | null;
  parentElement?: ElementLike | null;
  labels?: ArrayLike<{ textContent?: string | null }> | null;
  getAttribute?(name: string): string | null;
}

const ROLES = new Set(["button", "switch", "tab", "menuitem"]);
const INPUTS: Partial<Record<string, string>> = { checkbox: "checkbox", radio: "radio", submit: "button" };

/** The control's role, or `null` when the element is not a control. */
function controlRole(e: ElementLike): string | null {
  const role = e.getAttribute?.("role");
  if (role && ROLES.has(role)) return role;
  switch (e.tagName?.toUpperCase()) {
    case "BUTTON":
    case "SUMMARY":
      return "button";
    case "A":
      return "link";
    case "INPUT":
      return INPUTS[(e.getAttribute?.("type") ?? "").toLowerCase()] ?? null;
    default:
      return null;
  }
}

/** The accessible name, roughly: never `value`. */
function controlName(e: ElementLike): string {
  const named = e.getAttribute?.("data-telemetry-name") ?? e.getAttribute?.("aria-label");
  if (named) return named;
  if (e.tagName?.toUpperCase() === "INPUT") return e.labels?.[0]?.textContent ?? e.getAttribute?.("title") ?? "";
  return e.textContent || e.getAttribute?.("title") || "";
}

/**
 * The closest `button`, `a`, `[role=button|switch|tab|menuitem]`, `summary` or
 * `input[type=checkbox|radio|submit]`, as a scrubbed name (80 characters at most) and a role.
 * `null` when there is none, or when anything from the target up is `[data-telemetry="off"]`.
 */
export function describeControl(target: unknown): { name: string; role: string } | null {
  let found: { name: string; role: string } | null = null;
  for (let e = target as ElementLike | null | undefined; e; e = e.parentElement) {
    if (e.getAttribute?.("data-telemetry") === "off") return null;
    if (!found) {
      const role = controlRole(e);
      if (role) found = { name: scrubText(controlName(e), "name"), role };
    }
  }
  return found;
}

/** Type, scrubbed message and stack, and the dedupe key (type + message + first frame). */
export function describeError(e: unknown): { type: string; message: string; stack: string; key: string } {
  let type: string;
  let message: string;
  let stack = "";
  if (e instanceof Error) {
    type = e.name || "Error";
    message = e.message;
    stack = typeof e.stack === "string" ? e.stack : "";
  } else {
    type = e === null ? "null" : typeof e;
    try {
      message = String(e);
    } catch {
      message = "";
    }
  }
  const scrubbedStack = scrubText(stack, "stack");
  const frame = scrubbedStack.split("\n").find((l) => /^\s*at\s|@/.test(l))?.trim() ?? "";
  const scrubbedMessage = scrubText(message, "message");
  return { type, message: scrubbedMessage, stack: scrubbedStack, key: `${type}\n${scrubbedMessage}\n${frame}` };
}
