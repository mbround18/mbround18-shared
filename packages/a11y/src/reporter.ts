/**
 * The a11y run's reporter: applies the exceptions file across every worker, prints stale
 * entries and the summary line, and fails the run on a stale entry.
 *
 * In `playwright.a11y.config.ts`:
 * `reporter: [['list'], ['@mbround18/a11y/reporter', { app: 'web', exceptions: 'a11y-exceptions.json' }]]`
 */
import { dirname, isAbsolute, resolve } from "node:path";
import type { FullConfig, FullResult, Reporter, TestCase, TestResult } from "@playwright/test/reporter";
import { summaryLine } from "./axe.ts";
import { loadExceptions, staleExceptions, type Exception } from "./exceptions.ts";

export type A11yReporterOptions = {
  /** The app's name, for the output lines. */
  app?: string;
  /** The exceptions file, relative to the config file. */
  exceptions?: string;
};

type Note = { path: string; known: string[]; unknown: number };

export default class A11yReporter implements Reporter {
  private readonly app: string;
  private readonly file: string | undefined;
  private exceptions: Exception[] = [];
  private readonly used = new Set<string>();
  private readonly paths = new Set<string>();
  private readonly widths = new Set<string>();
  private readonly schemes = new Set<string>();
  private violations = 0;
  private known = 0;
  /** Tests that failed before recording what they found (a timeout, a page that never settled). */
  private unfinished = 0;

  constructor(options: A11yReporterOptions = {}) {
    this.app = options.app ?? "a11y";
    this.file = options.exceptions;
  }

  onBegin(config: FullConfig): void {
    if (!this.file) return;
    const base = config.configFile ? dirname(config.configFile) : config.rootDir;
    this.exceptions = loadExceptions(isAbsolute(this.file) ? this.file : resolve(base, this.file));
  }

  onTestEnd(test: TestCase, result: TestResult): void {
    const annotations = result.annotations.length ? result.annotations : test.annotations;
    const notes = annotations.flatMap((a) => (a.type === "a11y" && a.description ? [a.description] : []));
    if (!notes.length) {
      if (result.status !== "passed" && result.status !== "skipped") this.unfinished++;
      return;
    }
    const project = test.parent.project();
    this.widths.add(String(project?.use.viewport?.width ?? project?.name ?? "default"));
    this.schemes.add(project?.use.colorScheme ?? "light");
    for (const description of notes) {
      const note = JSON.parse(description) as Note;
      this.paths.add(note.path);
      for (const key of note.known) this.used.add(key);
      this.known += note.known.length;
      this.violations += note.unknown;
    }
  }

  onEnd(): Promise<{ status?: FullResult["status"] } | undefined> {
    // A check that never got to its audit used no entries, so judging staleness would blame the
    // list for the failure (a busy run once reported two phone-only entries stale this way).
    // The run fails on that test anyway; the list is judged on the next complete run.
    const stale = this.unfinished ? [] : staleExceptions(this.exceptions, this.used, [...this.paths]);
    if (this.unfinished) {
      console.log(`${this.app}: ${String(this.unfinished)} test(s) failed before recording findings; stale exceptions not judged this run`);
    }
    for (const e of stale) {
      console.log(
        `${this.app} ${e.route}: stale exception ${e.rule}${e.target ? ` [${e.target}]` : ""} (${e.task}) — nothing matches it any more; remove it`,
      );
    }
    console.log(
      summaryLine({
        routes: this.paths.size,
        widths: this.widths.size,
        schemes: this.schemes.size,
        violations: this.violations,
        known: this.known,
        stale: stale.length,
      }),
    );
    return Promise.resolve(stale.length ? { status: "failed" } : undefined);
  }
}
