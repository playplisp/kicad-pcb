// Runs the wasm_smoke module (examples/wasm_smoke.rs) on a board in Node, with no WASI and no imports: the
// module must need nothing from the host, as in a browser. Usage: node smoke.mjs <wasm_smoke.wasm> <board>.
import { readFileSync } from "node:fs";

const [wasmPath, boardPath] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(readFileSync(wasmPath), {});
const { memory, alloc, smoke, result_len } = instance.exports;
const text = new TextEncoder().encode(readFileSync(boardPath, "utf8"));
const p = alloc(text.length);
new Uint8Array(memory.buffer, p, text.length).set(text);
const out = smoke(p, text.length);
const report = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, out, result_len())));
console.log(JSON.stringify(report));
const ok =
  !report.error &&
  report.unchanged_writes_same_bytes &&
  report.tracks_after_write === report.tracks_before + 1 &&
  report.dump_bytes > 0;
if (!ok) {
  console.error("wasm smoke failed");
  process.exit(1);
}
