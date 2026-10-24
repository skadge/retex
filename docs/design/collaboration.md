# Editing together, without a server

Status: proposal (2026-10-24). Not started.

The browser version (`docs/design/browser.md`) is a static site: the
engine, the editor and the TeX files are served by GitLab Pages, and the
project lives in the browser. This note asks whether two or more people
can edit the same project at the same time, from a link one of them
shares, still without a server of ours.

In short: yes, for the editing itself; what no browser can do alone is
find the others (that needs a relay someone runs) and keep the project
when nobody has it open. Public relays cover the first, with some risk;
the second needs either acceptance ("waiting for someone who has the
project") or a small store, which would be the one piece of server.

## What the user sees

- A Share button gives a link, `https://…/#room=ID&k=KEY`. Whoever opens
  it joins the project: the files, the edits as they are typed, the
  others' cursors and selections.
- Each one builds the PDF in their own browser. Only the sources are
  shared (the engine is deterministic, so everyone sees the same PDF),
  never the PDF: no large transfers, no build server.
- Anyone with the link can edit; there are no accounts.

## Merging edits: a CRDT

Simultaneous edits are merged by a CRDT (a data structure whose copies
converge whatever the order in which they receive each other's changes).
Yjs is the candidate:

- the most used, about 20–30 KB compressed;
- a CodeMirror 5 binding (`y-codemirror`: the text, the others' cursors
  through Yjs's "awareness", an undo history per user), and one for
  CodeMirror 6 (`y-codemirror.next`) for when the editor moves to it;
- `y-indexeddb` keeps a copy in the browser, which can replace the
  current IndexedDB store.

The project is one Yjs document: a map from file paths to texts
(`Y.Text`) for the sources, and to references for the other files.
Figures and other binary files are not merged: each is stored by the
SHA-256 of its contents, sent whole to the peers that do not have it,
and the map holds the hash (replacing a figure is a new hash; the last
one written wins). Putting them in the document itself would make its
history grow with every replaced figure.

Automerge 3 and Loro are alternatives (both Rust compiled to
WebAssembly, 180–300 KB, without a CodeMirror 5 binding).

## Finding the others: signalling

Browsers can talk directly (WebRTC data channels), but to connect, two
browsers must first exchange a few messages (offers, network addresses)
through something both can reach. That is the part that needs someone
else's server:

- **Public relays used as a meeting point.** Trystero does this over
  Nostr relays (hundreds of public ones), MQTT brokers, BitTorrent
  trackers, IPFS or Firebase/Supabase, several at once for redundancy.
  Once connected, the data goes from browser to browser. Yjs updates go
  over it with a small provider (~150 lines, or `y-trystero`).
- y-webrtc's default public signalling servers are not reliable (some of
  its default list were on Heroku's former free tier); its authors
  advise running one's own.

**Direct connections fail for some users.** With symmetric NATs (mobile
carriers' CGNAT, company firewalls), two browsers can only reach each
other through a TURN relay that forwards the traffic; the usual estimate
is 10–25% of connections. STUN servers (to learn one's address) are free
(Google, Cloudflare); TURN servers are not, or only with credentials:
Cloudflare's (1000 GB a month free) needs a short-lived credential
signed with a secret key, so a small function to issue them.

## Security

As Excalidraw does it:

- The link's fragment (after `#`) is never sent to a server: it carries
  a random 256-bit key. Every update is encrypted with it (AES-GCM, Web
  Crypto) before it leaves the browser, so relays (and a store, below)
  only ever see ciphertext.
- The room's public name, which the relays see, is derived from the key
  (HKDF), so knowing the room does not give the key.
- Encrypted at the application level even over WebRTC (already
  encrypted): the same messages are then safe over any relay or store.

Limits: the link is the permission (anyone who has it can edit, and it
cannot be revoked except by moving the project to a new key); the relays
see the participants' IP addresses and when they are active.

## When nobody is online

The project is in the browsers of those who opened it. Someone who opens
the link while all of them are offline sees nothing until one comes
back (any of them, not only the author). Options, simplest first:

1. Say so ("waiting for someone who has this project"), and let anyone
   with a copy serve it.
2. Put a compressed, encrypted snapshot of the project in a file to send
   (or, for a few kilobytes of sources, in the link itself).
3. A store of encrypted snapshots, e.g. Cloudflare R2 or a Durable
   Object on a free tier: it holds ciphertext only.
4. A peer that is always on, such as retex on the command line (a
   `retex share` that keeps the project in a directory: the same
   protocol, from Rust).

## Cross-origin isolation

The page is cross-origin isolated (COOP/COEP, set by the service worker,
see `browser.md`). COEP restricts subresources loaded without CORS
(scripts, images, frames); WebSocket connections and WebRTC are not
subresources, so connections to relays should be unaffected (to be
checked first). The libraries should be served by the site rather than
from a CDN, like the engine.

## The plan

1. **Prototype** (1–2 weeks): Yjs over Trystero (Nostr and MQTT), the
   key in the fragment, a Share button, the others' cursors, text files
   only; no TURN, "waiting for a peer" when nobody is there. It tells us
   how often connections fail in practice.
2. **Complete** (3–5 weeks): figures by hash, the projects stored today
   moved into Yjs documents, reconnection, the list of who is there,
   tests.
3. **If needed** (about 1 week): one serverless function (free tier):
   TURN credentials, a WebSocket relay for those who cannot connect
   directly, the encrypted snapshot store.

## Risks

- Public relays disappear or limit their use (as Heroku's free tier
  did): use several kinds at once, keep the relay list in the site.
- Users who cannot connect directly (TURN, above).
- A project nobody has open is unavailable.
- The link is the only permission.
- `y-codemirror` (for CodeMirror 5) gets little maintenance: the editor
  should move to CodeMirror 6 first or with this.
- There is no well-known editor in production that works only between
  browsers: Excalidraw, tldraw and those built on Liveblocks relay
  through servers; PeerPad (Yjs over IPFS) was experimental.

## References

- Yjs editor bindings: https://docs.yjs.dev/ecosystem/editor-bindings/codemirror
- y-webrtc: https://github.com/yjs/y-webrtc
- Trystero: https://github.com/dmotz/trystero
- Automerge 3: https://automerge.org/blog/automerge-3/
- Excalidraw's end-to-end encryption: https://plus.excalidraw.com/blog/end-to-end-encryption
- TURN usage estimates: https://bloggeek.me/webrtcglossary/turn/
- Cloudflare Realtime (TURN) pricing: https://developers.cloudflare.com/realtime/pricing/
- COEP: https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Cross-Origin-Embedder-Policy
