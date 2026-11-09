import { useCallback, useEffect, useRef, useState } from "react";
import type { ReactNode, SubmitEvent } from "react";
import { createOutbox, httpSender, indexedDbStore, wasmPolicy, webLock } from "@mbround18/offline";
import { useQueue } from "@mbround18/offline/react";
import {
  type Annotations,
  barcodeDetectorSource,
  buzz,
  type Encounter,
  type EncounterPayload,
  encounterMutation,
  type Gathering,
  type Person,
  read,
  RepeatWindow,
  type ScanSource,
} from "@mbround18/capture";

interface Captured {
  readonly encounter: Encounter;
  readonly person?: Person;
  readonly annotations: Annotations;
}

/** A capture still on this device: shown at once, with the name read here, not by the server. */
interface Local {
  readonly key: string;
  readonly name: string;
}

// Encounters go through the 014 outbox: saved on the device first, sent with the FR-305 key as
// `Idempotency-Key`, so a retry after a lost response is replayed instead of recorded twice.
const outbox = createOutbox<EncounterPayload>({
  name: "example-capture",
  store: indexedDbStore("example-capture"),
  policy: wasmPolicy(),
  lock: webLock("example-capture"),
  send: httpSender({ url: () => "/api/capture/encounters" }),
});

// The same badge read again within 5 s (a camera sees it every frame) is one capture.
const repeats = new RepeatWindow(5_000);

async function json<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, init);
  if (!res.ok) throw new Error(`${url}: ${String(res.status)}`);
  return (await res.json()) as T;
}

const nameOf = (c: Captured): string =>
  c.person?.name?.value ?? c.encounter.reading?.name ?? c.encounter.reading?.id ?? c.encounter.raw ?? "(no name)";

export default function Capture(): ReactNode {
  const stats = useQueue(outbox);
  const [gathering, setGathering] = useState<Gathering | null | undefined>(undefined);
  const [tags, setTags] = useState<string[]>([]);
  const [list, setList] = useState<Captured[]>([]);
  const [local, setLocal] = useState<Local[]>([]);
  const [code, setCode] = useState("");
  const [preview, setPreview] = useState("");
  const [notice, setNotice] = useState("");
  const [camera, setCamera] = useState<"off" | "on" | "unsupported">("off");
  const video = useRef<HTMLVideoElement>(null);
  const source = useRef<ScanSource | null>(null);

  const refresh = useCallback(async (): Promise<void> => {
    setList(await json<Captured[]>("/api/capture/encounters"));
  }, []);

  useEffect(() => {
    void json<{ gathering: Gathering | null }>("/api/capture/now").then((n) => {
      setGathering(n.gathering);
    });
    void json<string[]>("/api/capture/tags").then(setTags);
    void refresh();
  }, [refresh]);

  // Once the outbox drains, the server's list replaces what was only on this device.
  useEffect(() => {
    if (stats.pending + stats.held + stats.sending > 0) return;
    void refresh().then(() => {
      setLocal([]);
    });
  }, [stats, refresh]);

  // The name from the badge, read on this device by the same Rust code the server runs.
  useEffect(() => {
    let live = true;
    if (code.trim() === "") {
      setPreview("");
      return;
    }
    void read(code).then((r) => {
      if (live) setPreview(r.name ?? r.id ?? "");
    });
    return () => {
      live = false;
    };
  }, [code]);

  const capture = useCallback(
    async (raw: string): Promise<void> => {
      if (gathering == null || raw.trim() === "") return;
      if (!repeats.accept(raw)) {
        setNotice("Already captured");
        return;
      }
      setNotice("");
      const reading = await read(raw);
      const item = await encounterMutation({
        tenant: gathering.tenant,
        context: { kind: "gathering", id: gathering.id },
        raw,
        occurred_at: new Date().toISOString(),
      });
      setLocal((l) => [{ key: item.key, name: reading.name ?? reading.id ?? raw }, ...l]);
      buzz();
      await outbox.enqueue(item);
    },
    [gathering],
  );

  const submit = (e: SubmitEvent<HTMLFormElement>): void => {
    e.preventDefault();
    void capture(code).then(() => {
      setCode("");
    });
  };

  const startCamera = async (): Promise<void> => {
    const el = video.current;
    if (el === null) return;
    const s = barcodeDetectorSource(el);
    if (s === null) {
      setCamera("unsupported");
      return;
    }
    el.srcObject = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "environment" } });
    await el.play();
    source.current = s;
    await s.start((raw) => {
      void capture(raw);
    });
    setCamera("on");
  };

  const stopCamera = (): void => {
    source.current?.stop();
    source.current = null;
    const stream = video.current?.srcObject;
    if (stream instanceof MediaStream) for (const t of stream.getTracks()) t.stop();
    setCamera("off");
  };

  useEffect(() => stopCamera, []);

  const toggle = async (c: Captured, tag: string): Promise<void> => {
    const on = c.annotations.tags.includes(tag);
    const next = on ? c.annotations.tags.filter((t) => t !== tag) : [...c.annotations.tags, tag];
    await json<Annotations>(`/api/capture/encounters/${c.encounter.id}/annotations`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ tags: next }),
    });
    await refresh();
  };

  if (gathering === undefined) return <p>Loading…</p>;
  if (gathering === null) return <p>No gathering is open right now.</p>;

  return (
    <section>
      <h1>Capture at {gathering.name}</h1>
      <form onSubmit={submit}>
        <label>
          Badge code{" "}
          <input
            name="code"
            value={code}
            autoComplete="off"
            onChange={(e) => {
              setCode(e.target.value);
            }}
          />
        </label>{" "}
        <button type="submit">Capture</button>
      </form>
      <p data-testid="preview">{preview}</p>
      <p data-testid="notice" role="status">
        {notice}
      </p>
      <p>
        {camera === "on" ? (
          <button type="button" onClick={stopCamera}>
            Stop camera
          </button>
        ) : (
          <button
            type="button"
            onClick={() => {
              void startCamera();
            }}
          >
            Scan with camera
          </button>
        )}
        {camera === "unsupported" && " This browser can't read codes from the camera; type the code instead."}
      </p>
      <video ref={video} muted playsInline hidden={camera !== "on"} width={320} />
      <p data-testid="waiting">{stats.pending + stats.held} waiting to send</p>
      <p>
        <a href="/api/capture/export.csv" download>
          Download CSV
        </a>
      </p>
      <ul aria-label="Encounters">
        {local.map((l) => (
          <li key={l.key} data-testid="encounter" data-state="local">
            {l.name} (on this device)
          </li>
        ))}
        {list.map((c) => (
          <li key={c.encounter.id} data-testid="encounter" data-state="sent">
            {nameOf(c)}{" "}
            {tags.map((tag) => (
              <button
                key={tag}
                type="button"
                aria-pressed={c.annotations.tags.includes(tag)}
                onClick={() => {
                  void toggle(c, tag);
                }}
              >
                {tag}
              </button>
            ))}
          </li>
        ))}
      </ul>
    </section>
  );
}
