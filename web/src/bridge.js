const MAX_BYTES = 2 * 1024 * 1024;
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

export class EngineBridge {
  constructor(instance) {
    this.exports = instance.exports;
  }
  static async load(url = new URL("./engine.wasm", import.meta.url)) {
    const response = await fetch(url);
    if (!response.ok)
      throw new Error(`Module load failed (${response.status})`);
    const data = await response.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(data, {});
    return new EngineBridge(instance);
  }
  call(request) {
    const bytes = encoder.encode(JSON.stringify(request));
    if (bytes.length > MAX_BYTES) throw new Error("Request exceeds 2 MiB");
    const ptr = this.exports.request_buffer(bytes.length);
    if (!ptr && bytes.length) throw new Error("Engine rejected request buffer");
    new Uint8Array(this.exports.memory.buffer, ptr >>> 0, bytes.length).set(
      bytes,
    );
    const length = this.exports.dispatch() >>> 0;
    const output = this.exports.response_buffer() >>> 0;
    if (length > MAX_BYTES) throw new Error("Response exceeds 2 MiB");
    const copy = new Uint8Array(
      this.exports.memory.buffer,
      output,
      length,
    ).slice();
    return JSON.parse(decoder.decode(copy));
  }
}
