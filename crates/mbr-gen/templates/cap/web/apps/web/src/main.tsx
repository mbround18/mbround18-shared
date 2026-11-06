import { StrictMode, Suspense, lazy } from "react";
import { createRoot } from "react-dom/client";

// Each page is its own chunk: add pages the same way.
const Home = lazy(() => import("./pages/Home.tsx"));

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Suspense fallback={<p>Loading…</p>}>
        <Home />
      </Suspense>
    </StrictMode>,
  );
}
