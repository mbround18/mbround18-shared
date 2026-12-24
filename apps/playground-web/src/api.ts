// The API's shapes; the server's are in apps/playground/src/{pipeline,runs,engines}.rs.

export type Tier = "draft" | "preview" | "final";

/** A line said over a clip: both are step names. */
export interface Spoken {
  clip: string;
  voice: string;
}

export type StepKind =
  | { kind: "text"; prompt: string }
  | { kind: "note"; words: string }
  | { kind: "board"; idea: string; shots: number }
  | { kind: "film"; clips: string[]; music: string | null; lines: Spoken[] }
  | { kind: "sound"; file: string; name: string }
  | { kind: "music"; prompt: string; seconds: number; seed: number | null }
  | { kind: "voice"; line: string; voice: string | null }
  | { kind: "image"; prompt: string; width: number; height: number; seed: number | null }
  | { kind: "svg"; route: "trace" | "draw"; prompt: string; from: string | null; palette: number }
  | {
      kind: "video";
      prompt: string;
      from: string | null;
      seconds: number;
      looping: boolean;
      tier: Tier;
      seed: number | null;
    }
  | { kind: "card"; title: string; body: string; from: string | null };

export type Kind = StepKind["kind"];
export type Step = { id: string } & StepKind;
export type State = "waiting" | "running" | "done" | "failed" | "cancelled" | "skipped";

export type StepRun = Step & {
  state: State;
  ms: number | null;
  reused: boolean;
  seed_used: number | null;
  text: string | null;
  files: string[];
  error: string | null;
};

export interface Run {
  id: string;
  created: string;
  state: State;
  steps: StepRun[];
}

export interface Engine {
  model: string;
  real: boolean;
  ready: boolean;
}

export interface Status {
  text: Engine;
  image: Engine;
  video: Engine;
  music: Engine;
  voice: Engine;
  /** The voices the narrator has; empty when it isn't answering. */
  voices: string[];
}

export interface Reuse {
  run: string;
  /** The first step to make again; without it, everything unchanged is kept. */
  step?: string;
}

async function call(path: string, init?: RequestInit): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(`/api/${path}`, init);
  } catch {
    throw new Error("The playground server isn't answering. Is `make playground` still running?");
  }
  if (response.ok) return response;
  const problem = (await response.json().catch(() => null)) as { error?: string } | null;
  throw new Error(problem?.error ?? `The server answered ${String(response.status)}.`);
}

const read = async <T>(path: string, init?: RequestInit): Promise<T> => (await call(path, init)).json() as Promise<T>;

export const getStatus = (): Promise<Status> => read("status");
export const getRuns = (): Promise<Run[]> => read("runs");
export const getRun = (id: string): Promise<Run> => read(`runs/${id}`);

export const startRun = (steps: readonly Step[], reuse?: Reuse, only?: readonly string[]): Promise<Run> =>
  read("runs", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ steps, reuse, only }),
  });

export async function cancelRun(id: string): Promise<void> {
  await call(`runs/${id}/cancel`, { method: "POST" });
}

/** Keeps a recording on the server, which answers with the name to use for it. */
export const addSound = (file: File): Promise<{ file: string; ms: number }> =>
  read(`sounds?name=${encodeURIComponent(file.name)}`, {
    method: "POST",
    headers: { "content-type": "application/octet-stream" },
    body: file,
  });

export const soundUrl = (file: string): string => `/api/sounds/${file}`;
export const fileUrl = (run: string, name: string): string => `/api/runs/${run}/files/${name}`;
export const isActive = (state: State | undefined): boolean => state === "waiting" || state === "running";
