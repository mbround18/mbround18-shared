import { StrictMode, Suspense, lazy } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter, Link, Route, Routes } from "react-router";
import { Provider } from "urql";
import { AuthGate } from "@mbround18/auth-client";
import { registerOfflineShell } from "@mbround18/offline";

import { client, store } from "./client";

// Every route is its own chunk.
const Home = lazy(() => import("./pages/Home"));
const Wasm = lazy(() => import("./pages/Wasm"));
const Offline = lazy(() => import("./pages/Offline"));
const Capture = lazy(() => import("./pages/Capture"));
const Approve = lazy(() => import("./pages/Approve"));

// Offline app shell (build only: `offlineShell()` emits `/sw.js`). Online-only if it fails.
registerOfflineShell().catch((err: unknown) => {
  console.warn("[example-web] offline shell not registered", err);
});

const root = document.getElementById("root");
if (root === null) throw new Error("#root missing from index.html");

createRoot(root).render(
  <StrictMode>
    <Provider value={client}>
      <AuthGate store={store} fallback={<p>Redirecting to sign-in…</p>}>
        <BrowserRouter>
          <nav>
            <Link to="/">Home</Link> · <Link to="/wasm">WASM</Link> · <Link to="/offline">Offline</Link> ·{" "}
            <Link to="/capture">Capture</Link> · <Link to="/approve">Approve</Link>
          </nav>
          <main>
            <Suspense fallback={<p>Loading…</p>}>
              <Routes>
                <Route path="/" element={<Home />} />
                <Route path="/wasm" element={<Wasm />} />
                <Route path="/offline" element={<Offline />} />
                <Route path="/capture" element={<Capture />} />
                <Route path="/approve" element={<Approve />} />
              </Routes>
            </Suspense>
          </main>
        </BrowserRouter>
      </AuthGate>
    </Provider>
  </StrictMode>,
);
