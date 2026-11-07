import { useEffect, useState } from "react";
import type { ReactNode, SubmitEvent } from "react";
import {
  createOutbox,
  createUploadQueue,
  httpSender,
  httpUploadTransport,
  indexedDbStore,
  type RejectedItem,
  wasmPolicy,
  webLock,
} from "@mbround18/offline";
import { useLeaveWarning, usePersistentStorage, useQueue, useWakeLock } from "@mbround18/offline/react";
import { createTelemetryBuffer, instrumentQueue, otlpTransport } from "@mbround18/offline/telemetry";

interface Note {
  readonly text: string;
}

// One outbox per page load, created with this lazily loaded chunk. The WASM policy loads on the
// first send, so typing a note never waits for it.
const outbox = createOutbox<Note>({
  name: "example-notes",
  store: indexedDbStore("example-notes"),
  policy: wasmPolicy(),
  lock: webLock("example-notes"),
  send: httpSender({ url: () => "/api/notes" }),
});

// Queue metrics go to the same-origin `/otel/` proxy, never straight to a collector.
const telemetry = createTelemetryBuffer({
  transport: otlpTransport({ logs: "/otel/v1/logs", metrics: "/otel/v1/metrics" }),
  resource: { "service.name": "example-web" },
});
instrumentQueue(telemetry, outbox, "notes");

// Files go to `/api/uploads` in 1 MiB chunks. They are copied to the device first, so a reload
// or a dropped connection resumes from the chunks the server already has.
const uploads = createUploadQueue({
  transport: httpUploadTransport("/api/uploads"),
  store: indexedDbStore("example-uploads"),
  policy: wasmPolicy(),
  scope: "example",
});
instrumentQueue(telemetry, uploads, "uploads");

const seconds = (ms: number): string => `${String(Math.floor(ms / 1000))} s`;
const percent = (sent: number, total: number): string =>
  `${String(total === 0 ? 100 : Math.floor((sent / total) * 100))}%`;
const rate = (bps: number | null): string => (bps === null ? "–" : `${(bps / 1024).toFixed(1)} KiB/s`);

export default function Offline(): ReactNode {
  const stats = useQueue(outbox);
  const persisted = usePersistentStorage();
  const upload = useQueue(uploads);
  const waiting = stats.pending + stats.held;
  useWakeLock(stats.sending > 0 || upload.sending > 0);
  useLeaveWarning(waiting > 0 || upload.pending + upload.held > 0);
  const [text, setText] = useState("");
  const [rejected, setRejected] = useState<RejectedItem<Note>[]>([]);

  useEffect(() => {
    let live = true;
    void outbox.rejected().then((items) => {
      if (live) setRejected(items);
    });
    return () => {
      live = false;
    };
  }, [stats]);

  useEffect(() => {
    void uploads.restore();
  }, []);

  const submit = (e: SubmitEvent<HTMLFormElement>): void => {
    e.preventDefault();
    if (text.trim() === "") return;
    void outbox.enqueue({ key: "notes", kind: "note", payload: { text } }).then(() => {
      setText("");
    });
  };

  return (
    <section>
      <h1>Offline notes</h1>
      <form onSubmit={submit}>
        <label>
          Note{" "}
          <input
            name="text"
            value={text}
            maxLength={500}
            onChange={(e) => {
              setText(e.target.value);
            }}
          />
        </label>{" "}
        <button type="submit">Save</button>
      </form>
      <p data-testid="waiting">
        {waiting} waiting to send{stats.policy === "unavailable" ? " (sync unavailable)" : ""}
      </p>
      <p data-testid="queue-detail">
        Oldest {seconds(stats.oldestAgeMs)} · {rate(stats.rateBps)}
      </p>
      <p data-testid="storage">
        Device storage: {persisted}
        {persisted === "denied" && (
          <span role="note">
            {" "}
            — the browser may clear unsent notes under storage pressure. Stay online until they send.
          </span>
        )}
      </p>
      <h2>Uploads</h2>
      <label>
        Files{" "}
        <input
          type="file"
          multiple
          onChange={(e) => {
            const files = [...(e.target.files ?? [])];
            e.target.value = "";
            void uploads.add(files);
          }}
        />
      </label>
      <p data-testid="parallel">{uploads.parallel()} in parallel</p>
      <ul aria-label="Uploads">
        {uploads.items().map((item) => (
          <li key={item.uid} data-testid="upload" data-state={item.state} data-key={item.key}>
            {item.name}: {item.state} {percent(item.sent, item.total)}
            {item.error !== undefined && ` (${item.error})`}
            {item.state === "failed" && (
              <button
                type="button"
                onClick={() => {
                  uploads.retry(item.uid);
                }}
              >
                Retry
              </button>
            )}
          </li>
        ))}
      </ul>
      {rejected.length > 0 && (
        <ul aria-label="Not sent">
          {rejected.map((item) => (
            <li key={item.id}>
              “{item.payload.text}” was refused: {item.reason}{" "}
              <button
                type="button"
                onClick={() => {
                  void outbox.dismiss(item.id);
                }}
              >
                Dismiss
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
