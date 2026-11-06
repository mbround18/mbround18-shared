import { StrictMode, Suspense, lazy } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter, Link, Route, Routes } from "react-router";
import { Provider } from "urql";
import { AuthGate } from "@mbround18/auth-client";

import { client, store } from "./client";

// Every route is its own chunk.
const Home = lazy(() => import("./pages/Home"));
const Wasm = lazy(() => import("./pages/Wasm"));

const root = document.getElementById("root");
if (root === null) throw new Error("#root missing from index.html");

createRoot(root).render(
  <StrictMode>
    <Provider value={client}>
      <AuthGate store={store} fallback={<p>Redirecting to sign-in…</p>}>
        <BrowserRouter>
          <nav>
            <Link to="/">Home</Link> · <Link to="/wasm">WASM</Link>
          </nav>
          <main>
            <Suspense fallback={<p>Loading…</p>}>
              <Routes>
                <Route path="/" element={<Home />} />
                <Route path="/wasm" element={<Wasm />} />
              </Routes>
            </Suspense>
          </main>
        </BrowserRouter>
      </AuthGate>
    </Provider>
  </StrictMode>,
);
