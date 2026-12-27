// Generated from src/csp-check.ts by `make node-js`. Do not edit.
const RULES = [
    [/<script\b(?![^>]*\ssrc\s*=)[^>]*>/i, "inline <script>"],
    [/<[a-z][^>]*\son[a-z]+\s*=/i, "inline event handler (on*=)"],
    [/\s(?:src|href)\s*=\s*["']?\s*javascript:/i, "javascript: URL"],
    [/\s(?:src|href)\s*=\s*["']?\s*data:/i, "data: URL"],
    [/<[a-z][^>]*\sstyle\s*=/i, "inline style attribute"],
];
/** Reasons `html` would break a strict `script-src 'self'; style-src 'self'` policy. Empty when clean. */
export function findCspViolations(html) {
    return RULES.filter(([re]) => re.test(html)).map(([, reason]) => reason);
}
/**
 * Fail the build when an emitted `.html` file needs `unsafe-inline` or `data:`, or when
 * `build.assetsInlineLimit` is not `0` (inlined assets become `data:` URLs).
 */
export function cspCheckPlugin() {
    let inlineLimit = 0;
    const decoder = new TextDecoder();
    return {
        name: "mbround18:csp-check",
        apply: "build",
        enforce: "post",
        configResolved(config) {
            inlineLimit = config.build.assetsInlineLimit;
        },
        generateBundle: {
            order: "post",
            handler(_options, bundle) {
                if (inlineLimit !== 0) {
                    this.error("CSP check failed: build.assetsInlineLimit must be 0 (inlined assets become data: URLs)");
                }
                for (const [fileName, output] of Object.entries(bundle)) {
                    if (output.type !== "asset" || !fileName.endsWith(".html"))
                        continue;
                    const html = typeof output.source === "string" ? output.source : decoder.decode(output.source);
                    const reasons = findCspViolations(html);
                    if (reasons.length > 0)
                        this.error(`CSP check failed in ${fileName}: ${reasons.join("; ")}`);
                }
            },
        },
    };
}
