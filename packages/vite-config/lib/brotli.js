// Generated from src/brotli.ts by `make node-js`. Do not edit.
import { readdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { promisify } from "node:util";
import { brotliCompress, constants } from "node:zlib";
const compress = promisify(brotliCompress);
/** File extensions that get a precompressed `.br` sibling. */
export const BROTLI_EXTENSIONS = [".js", ".mjs", ".css", ".html", ".svg", ".json", ".wasm"];
/** Write `<file>.br` for every eligible file under `dir`. Originals are never touched. */
export async function brotliDir(dir, opts = {}) {
    const minSize = opts.minSize ?? 1024;
    const quality = opts.quality ?? 11;
    const entries = await readdir(dir, { recursive: true, withFileTypes: true });
    let files = 0;
    let bytesIn = 0;
    let bytesOut = 0;
    for (const entry of entries) {
        if (!entry.isFile() || !BROTLI_EXTENSIONS.includes(path.extname(entry.name)))
            continue;
        const file = path.join(entry.parentPath, entry.name);
        const input = await readFile(file);
        if (input.byteLength <= minSize)
            continue;
        const output = await compress(input, {
            params: {
                [constants.BROTLI_PARAM_QUALITY]: quality,
                [constants.BROTLI_PARAM_SIZE_HINT]: input.byteLength,
            },
        });
        await writeFile(`${file}.br`, output);
        files += 1;
        bytesIn += input.byteLength;
        bytesOut += output.byteLength;
    }
    return { files, bytesIn, bytesOut };
}
const kib = (n) => (n / 1024).toFixed(1);
/**
 * Precompress build output with Brotli in `closeBundle`. Build only; never registered in `serve`.
 * The Rust static server picks the `.br` sibling when the client accepts `br`.
 */
export function brotliPlugin(opts = {}) {
    let outDir;
    let logger;
    return {
        name: "mbround18:brotli",
        apply: "build",
        configResolved(config) {
            outDir = path.resolve(config.root, config.build.outDir);
            logger = config.logger;
        },
        async closeBundle(error) {
            if (outDir === undefined || error !== undefined)
                return;
            const { files, bytesIn, bytesOut } = await brotliDir(outDir, opts);
            logger?.info(`brotli: ${String(files)} files, ${kib(bytesIn)} KiB → ${kib(bytesOut)} KiB`);
        },
    };
}
