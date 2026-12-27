// Generated from src/probes.ts by `make node-js`. Do not edit.
/** Form controls whose border is under `min`:1 against the background behind them (WCAG 1.4.11). */
export function weakBorders(min = 3) {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx)
        throw new Error("weakBorders: no 2d canvas context");
    // The canvas resolves any CSS colour the browser knows (oklch, color-mix…) to sRGB bytes.
    const rgba = (c) => {
        ctx.clearRect(0, 0, 1, 1);
        ctx.fillStyle = "#000";
        ctx.fillStyle = c;
        ctx.fillRect(0, 0, 1, 1);
        const d = ctx.getImageData(0, 0, 1, 1).data;
        return [d[0] ?? 0, d[1] ?? 0, d[2] ?? 0, (d[3] ?? 0) / 255];
    };
    const lum = ([r = 0, g = 0, b = 0]) => {
        const f = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
        return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const behind = (el) => {
        for (let p = el.parentElement; p; p = p.parentElement) {
            const c = rgba(getComputedStyle(p).backgroundColor);
            if (c[3] > 0.5)
                return c;
        }
        return [255, 255, 255, 1];
    };
    const weak = [];
    for (const el of Array.from(document.querySelectorAll("input, select, textarea, [role=combobox]"))) {
        const box = el.getBoundingClientRect();
        const style = getComputedStyle(el);
        if (!box.width || style.visibility === "hidden" || style.borderTopStyle === "none" || parseFloat(style.borderTopWidth) === 0)
            continue;
        const border = rgba(style.borderTopColor);
        if (border[3] < 0.5)
            continue;
        const [a, b] = [lum(border), lum(behind(el))];
        const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
        if (ratio < min) {
            weak.push({
                rule: "weak-border",
                impact: "serious",
                target: `${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""}`,
                help: `border ${ratio.toFixed(2)}:1, under ${String(min)}:1 against what is behind it`,
            });
        }
    }
    return weak;
}
/**
 * Visible controls smaller than `min`×`min` with another control within `min / 2` of their
 * centre (WCAG 2.5.8 target size, minimum, and its spacing exception).
 */
export function smallTargets(min = 44) {
    const selector = "a[href], button, input, select, textarea, [role=button], [role=combobox], [role=option], [role=menuitem], [role=tab], [role=checkbox], [role=switch], [role=radio]";
    const target = (el) => el.closest("label") ?? el;
    // Nothing anyone can tap: hidden from assistive tech and the pointer (a component library's
    // native <select> or checkbox input behind its styled control), or clipped to nothing until
    // focused (an sr-only skip link).
    const untappable = (el) => {
        if (el.closest('[aria-hidden="true"], [inert]'))
            return true;
        const style = getComputedStyle(el);
        // eslint-disable-next-line @typescript-eslint/no-deprecated -- `clip` is how sr-only utilities still hide skip links
        return style.clip === "rect(0px, 0px, 0px, 0px)" || style.clipPath === "inset(50%)";
    };
    // What a person would call it: its text, else its label (a checkbox's is usually beside it).
    const name = (el) => {
        const byId = (ids) => (ids ?? "").split(/\s+/).map((id) => document.getElementById(id)?.textContent.trim() ?? "").join(" ").trim();
        const labels = el.labels;
        return (el.textContent.trim() ||
            el.getAttribute("aria-label")?.trim() ||
            byId(el.getAttribute("aria-labelledby")) ||
            (labels?.length ? Array.from(labels).map((l) => l.textContent.trim()).join(" ").trim() : ""));
    };
    const all = [...new Set(Array.from(document.querySelectorAll(selector)).filter((el) => !untappable(el)).map(target))].filter((el) => {
        const box = el.getBoundingClientRect();
        // A link inside a sentence is exempt, as WCAG 2.5.8 allows.
        const inline = el.tagName === "A" && Boolean(el.closest("p, li"));
        return box.width > 0 && box.height > 0 && !inline && getComputedStyle(el).visibility !== "hidden";
    });
    const boxes = all.map((el) => el.getBoundingClientRect());
    const radius = min / 2;
    const small = [];
    all.forEach((el, i) => {
        const box = boxes[i];
        if (!box || (box.width >= min && box.height >= min))
            return;
        const cx = box.left + box.width / 2;
        const cy = box.top + box.height / 2;
        const reach = { left: cx - radius, right: cx + radius, top: cy - radius, bottom: cy + radius };
        const crowded = boxes.some((b, j) => j !== i && b.left < reach.right && b.right > reach.left && b.top < reach.bottom && b.bottom > reach.top && !el.contains(all[j] ?? null) && !all[j]?.contains(el));
        if (crowded) {
            const role = el.getAttribute("role");
            small.push({
                rule: "small-target",
                impact: "moderate",
                target: `${el.tagName.toLowerCase()}${role ? `[role=${role}]` : ""} "${name(el).slice(0, 30)}"`,
                help: `${String(Math.round(box.width))}×${String(Math.round(box.height))}, under ${String(min)}×${String(min)} with another control within reach`,
            });
        }
    });
    return small;
}
/** One h1, a title, and a name on every nav when there is more than one (WCAG 1.3.1, 2.4.2, 2.4.1). */
export function semantics() {
    const found = [];
    const h1 = document.querySelectorAll("h1").length;
    if (h1 !== 1)
        found.push({ rule: "one-h1", impact: "moderate", target: "h1", help: `${String(h1)} main headings (h1), not 1` });
    if (!document.title.trim())
        found.push({ rule: "title", impact: "serious", target: "title", help: "the page has no title" });
    const navs = Array.from(document.querySelectorAll("nav"));
    if (navs.length > 1) {
        navs.forEach((nav, i) => {
            const named = Boolean(nav.getAttribute("aria-label")?.trim() || nav.getAttribute("aria-labelledby")?.trim());
            if (!named) {
                found.push({
                    rule: "nav-name",
                    impact: "moderate",
                    target: nav.id ? `nav#${nav.id}` : `nav:nth(${String(i + 1)} of ${String(navs.length)})`,
                    help: `one of ${String(navs.length)} navs has no aria-label or aria-labelledby to tell it apart`,
                });
            }
        });
    }
    return found;
}
/**
 * The focused element painted over by a visible fixed or sticky element that is not one of its
 * ancestors (WCAG 2.4.11). `stickySelectors` names the app's header, bottom nav and so on.
 *
 * Overlapping boxes are not enough: what is drawn on top is what counts (a skip link fixed over
 * the header with a higher `z-index` is in plain sight). So where the boxes overlap, points are
 * sampled and the browser is asked what it paints there, top to bottom; the focused element is
 * hidden where part of the sticky element comes before any part of the focused one. A point the
 * focused element does not paint (the corner of a rounded pill) says nothing either way. Hit
 * testing skips `pointer-events: none`, so both take pointer events while they are sampled.
 */
export function obscuredFocus(stickySelectors) {
    const focused = document.activeElement;
    if (!focused || focused === document.body || focused === document.documentElement)
        return null;
    const box = focused.getBoundingClientRect();
    if (!box.width && !box.height)
        return null;
    const describe = (el) => `${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""}`;
    /** Run `fn` with `els` taking pointer events, then put their `style` back as it was. */
    const hittable = (els, fn) => {
        const saved = els.map((el) => [el, el.getAttribute("style")]);
        for (const el of els)
            el.style.setProperty("pointer-events", "auto", "important");
        try {
            return fn();
        }
        finally {
            for (const [el, style] of saved) {
                if (style === null)
                    el.removeAttribute("style");
                else
                    el.setAttribute("style", style);
            }
        }
    };
    for (const selector of stickySelectors) {
        for (const el of Array.from(document.querySelectorAll(selector))) {
            if (el.contains(focused))
                continue;
            const style = getComputedStyle(el);
            if (style.position !== "fixed" && style.position !== "sticky")
                continue;
            if (style.visibility === "hidden" || style.display === "none")
                continue;
            const over = el.getBoundingClientRect();
            if (!over.width || !over.height)
                continue;
            // The part of the focused element under the sticky one, within the window.
            const left = Math.max(box.left, over.left, 0);
            const right = Math.min(box.right, over.right, window.innerWidth);
            const top = Math.max(box.top, over.top, 0);
            const bottom = Math.min(box.bottom, over.bottom, window.innerHeight);
            if (left >= right || top >= bottom)
                continue;
            // A 5 × 5 grid, half a pixel in from the edges so a shared border is not counted.
            const steps = [0, 0.25, 0.5, 0.75, 1];
            const xs = steps.map((f) => left + 0.5 + f * (right - left - 1));
            const ys = steps.map((f) => top + 0.5 + f * (bottom - top - 1));
            const covered = hittable([el, focused], () => xs.some((x) => ys.some((y) => {
                const stack = document.elementsFromPoint(x, y);
                const mine = stack.findIndex((hit) => focused.contains(hit));
                const theirs = stack.findIndex((hit) => el.contains(hit));
                return mine >= 0 && theirs >= 0 && theirs < mine;
            })));
            if (covered) {
                return {
                    rule: "focus-obscured",
                    impact: "serious",
                    target: describe(focused),
                    help: `the focused element is under ${describe(el)} (${selector})`,
                };
            }
        }
    }
    return null;
}
