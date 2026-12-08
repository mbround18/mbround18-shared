/** One problem on one page, from axe or one of this package's own probes. */
export type Finding = {
  /** An axe rule id, or one of ours: `weak-border`, `small-target`, `one-h1`, `title`, `nav-name`, `focus-obscured`. */
  rule: string;
  impact: "minor" | "moderate" | "serious" | "critical";
  /** A selector, or the best description of the element the probe can give. */
  target: string;
  help: string;
};

/** A WCAG conformance level. */
export type Level = "A" | "AA" | "AAA";
