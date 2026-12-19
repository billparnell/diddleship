# diddleship

Fork of sparshg/battleship (MIT): two-player online ship-hunting game. Kept on
its original stack, deployed to Railway as one service. No database.

## Stack
- `src/` Rust server: Axum 0.7 + socketioxide (Socket.IO).
  - `main.rs` — socket event handlers (thin), static file fallback, prune timer.
  - `game.rs` — in-memory `Store` (rooms + players behind `Arc<Mutex<_>>`), all
    game rules, unit tests. Methods are sync; never hold the lock across `.await`.
  - `board.rs` — board helpers (sunk detection, redundant-miss marking).
- `app/` SvelteKit 5 static build (Tailwind + daisyUI). Socket client in
  `app/src/lib/state.svelte.ts` (dev → `ws://localhost:3000`, prod → same origin).
- State is lost on restart/deploy (live games end). Abandoned seats are held
  `ABANDONED_TTL` (3h) for reconnects, then pruned; `MAX_ROOMS` = 1000 (at the
  cap, rooms whose players are all disconnected are evicted first).

## Security model (2026-12-18 review)
- Reconnect = per-seat secret token (128-bit, `session` event, sent only to that
  socket; client keeps it in sessionStorage and sends it as `auth.session`).
  Socket ids are broadcast to the room and are **never** credentials.
- No seat takeover by room code. Closing the tab forfeits the seat (refresh is fine).
- Server validates uploaded boards (`Board::is_valid_fleet`: 5,4,3,3,2, straight,
  non-touching incl. diagonals — same rule as client placement) and only starts
  a game when both players are `ready` with valid boards. Don't log tokens.

## Protocol (Ready, 2026-12-18)
- Client sends `ready(board)` / `unready` (ack `{ok}` or `{ok:false,error}`);
  server sends `ready-state {room, you, opponent}`, `placement-restore` on
  refresh before the start. Start = `Store::try_start`. Details: TECH_DESIGN.
- Client: placement rules in `app/src/lib/fleet.ts`; players tap Ready (Phase 2, 2026-12-19).

## Run
- `cargo test` — unit tests (if `cargo` isn't on PATH: `~/.cargo/bin/cargo`) (green before commit). CI also runs clippy + fmt --check.
- `cd app && npm ci && npm run build`, then `cargo run --release` → http://localhost:3000
- Rust installed via rustup (1.100.1 as of 2026-12-18); Dockerfile pins the same version.

## Env vars
- `PORT` (Railway injects; default 3000), `STATIC_DIR` (set in Dockerfile; default `app/build`).

## Docs
- `PRODUCT_BRIEF.md` — what it is, who for, decisions.
- `TECH_DESIGN.md` — architecture, protocol, security model, visual-system gaps, with reasoning.
- `BACKLOG.md` — current phases (top unchecked = next task), deploy steps, log.
- `scripts/e2e.mjs` — two-player socket test: `node scripts/e2e.mjs [url]`
  (start the server first: `cargo run --release` after `cd app && npm run build`).
- `scripts/ui-375.mjs` — two-tab headless-Chrome game at 375px with layout
  audit: `node scripts/ui-375.mjs [url] [screenshot-dir]` (Chrome on port 9333).
