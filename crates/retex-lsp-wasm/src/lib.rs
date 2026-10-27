//! The retex language server (retex-lsp) as a WebAssembly module
//! (`wasm32-unknown-unknown`), for the browser editor's LSP worker
//! (`web/lsp-worker.js`); built by `cargo xtask wasm --site`.
//!
//! The worker writes an input, as JSON (`retex_lsp::host`), into the
//! buffer whose address `retex_lsp_input(len)` returns, calls
//! `retex_lsp_handle()`, and reads the outputs (JSON) at the address it
//! returns, `retex_lsp_output_len()` bytes. Both buffers belong to the
//! module, and Rust never takes a pointer from the worker, so the only
//! `unsafe` is the exports' `no_mangle`.

#[cfg(target_arch = "wasm32")]
#[allow(unsafe_code)] // audited: see ARCHITECTURE.md
mod exports {
    use std::cell::RefCell;

    use retex_lsp::Server;

    thread_local! {
        static SERVER: RefCell<Server> = RefCell::new(Server::new());
        static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    /// The buffer for the next input, `len` bytes: its address.
    #[unsafe(no_mangle)]
    pub extern "C" fn retex_lsp_input(len: usize) -> *mut u8 {
        INPUT.with_borrow_mut(|b| {
            b.clear();
            b.resize(len, 0);
            b.as_mut_ptr()
        })
    }

    /// Handles the input written in the buffer: the address of the
    /// outputs.
    #[unsafe(no_mangle)]
    pub extern "C" fn retex_lsp_handle() -> *const u8 {
        let input = INPUT.with_borrow_mut(std::mem::take);
        let text = String::from_utf8_lossy(&input);
        let out = SERVER.with_borrow_mut(|s| retex_lsp::host::handle_json(s, &text));
        OUTPUT.with_borrow_mut(|o| {
            *o = out.into_bytes();
            o.as_ptr()
        })
    }

    /// The length of the outputs, in bytes.
    #[unsafe(no_mangle)]
    pub extern "C" fn retex_lsp_output_len() -> usize {
        OUTPUT.with_borrow(Vec::len)
    }
}
