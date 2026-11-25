import { useState } from "react";
import type { ReactNode } from "react";
import { withApproval } from "@mbround18/auth-client";
import { fetchSession, registerPasskey } from "@mbround18/auth-client/passkeys";

async function csrf(): Promise<string> {
  return (await fetchSession()).csrfToken;
}

async function addPasskey(): Promise<string> {
  const token = await csrf();
  await registerPasskey("example-web", { csrfToken: () => token });
  return "Passkey added";
}

/** `POST /api/deploy` is behind `#[require_approval]`; the passkey prompt appears only when asked. */
async function deploy(): Promise<string> {
  const token = await csrf();
  const res = await withApproval((headers) => {
    headers.set("content-type", "application/json");
    headers.set("x-csrf-token", token);
    return fetch("/api/deploy", { method: "POST", headers, body: JSON.stringify({ release: "v2" }) });
  });
  if ("cancelled" in res) return "Cancelled";
  if (!res.ok) {
    const body = (await res.json()) as { code?: string };
    return `Denied: ${body.code ?? String(res.status)}`;
  }
  return "Deployed v2";
}

export default function Approve(): ReactNode {
  const [status, setStatus] = useState("");
  const run = (action: () => Promise<string>) => () => {
    setStatus("Working…");
    action().then(setStatus, (err: unknown) => {
      setStatus(`Failed: ${err instanceof Error ? err.message : String(err)}`);
    });
  };
  return (
    <section>
      <h1>Passkey approval</h1>
      <button type="button" onClick={run(addPasskey)}>
        Add passkey
      </button>
      <button type="button" onClick={run(deploy)}>
        Deploy
      </button>
      <p data-testid="approval-status" aria-live="polite">
        {status}
      </p>
    </section>
  );
}
