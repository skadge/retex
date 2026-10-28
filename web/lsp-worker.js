// The language server's worker: retex-lsp compiled to WebAssembly
// (lsp.wasm, from crates/retex-lsp-wasm), beside the build worker so that
// it answers while a build runs. Each message from the page is an input
// as JSON (crates/retex-lsp/src/host.rs); the answer is its outputs, as
// JSON, in the same order.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

const server = WebAssembly.instantiateStreaming(fetch('lsp.wasm?build=@BUILD@'), {})
  .then(({ instance }) => instance.exports);

/// The outputs of input `text`: written into the module's input buffer,
/// handled, read from its output buffer.
function handle(lsp, text) {
  const bytes = encoder.encode(text);
  const at = lsp.retex_lsp_input(bytes.length);
  new Uint8Array(lsp.memory.buffer, at, bytes.length).set(bytes);
  const out = lsp.retex_lsp_handle();
  return decoder.decode(new Uint8Array(lsp.memory.buffer, out, lsp.retex_lsp_output_len()));
}

// The messages wait for the module in the order they came.
self.onmessage = async ({ data }) => {
  try {
    self.postMessage({ seq: data.seq, outputs: handle(await server, data.input) });
  } catch (e) {
    // The module stopped (a panic) or did not load: the page starts
    // another worker.
    self.postMessage({ seq: data.seq, error: String(e.stack ?? e) });
  }
};
