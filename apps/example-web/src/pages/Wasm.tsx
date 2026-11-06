import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { createLazyWasm } from "@mbround18/wasm-loader";

const loadWasm = createLazyWasm(() => import("@mbround18/example-wasm"));

type State = { readonly kind: "loading" } | { readonly kind: "ready"; readonly text: string } | { readonly kind: "failed" };

export default function Wasm(): ReactNode {
  const [state, setState] = useState<State>({ kind: "loading" });

  useEffect(() => {
    let live = true;
    loadWasm().then(
      (mod) => {
        const source = "isStub" in mod ? "stub" : "wasm";
        if (live) setState({ kind: "ready", text: `validate("x") = ${String(mod.validate("x"))} (${source})` });
      },
      () => {
        if (live) setState({ kind: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, []);

  if (state.kind === "loading") return <p>Loading WASM…</p>;
  if (state.kind === "failed") return <p role="alert">WASM failed to load.</p>;
  return <p data-testid="wasm-result">{state.text}</p>;
}
