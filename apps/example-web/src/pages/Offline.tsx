import { useEffect, useState, useSyncExternalStore } from "react";
import type { ReactNode, SubmitEvent } from "react";
import {
  createOutbox,
  httpSender,
  indexedDbStore,
  type RejectedItem,
  wasmPolicy,
  webLock,
} from "@mbround18/offline";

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

export default function Offline(): ReactNode {
  const stats = useSyncExternalStore(outbox.subscribe, outbox.stats);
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
        {stats.pending + stats.held} waiting to send{stats.policy === "unavailable" ? " (sync unavailable)" : ""}
      </p>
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
