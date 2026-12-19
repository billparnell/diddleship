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
  `ABANDONED_TTL` (3h) for reconnects, then pruned; `MAX_ROOMS` = 1000.

## Run
- `cargo test` — unit tests (green before commit). CI also runs clippy + fmt --check.
- `cd app && npm ci && npm run build`, then `cargo run --release` → http://localhost:3000
- Rust installed via rustup (1.100.1 as of 2026-12-18); Dockerfile pins the same version.

## Env vars
- `PORT` (Railway injects; default 3000), `STATIC_DIR` (set in Dockerfile; default `app/build`).

## Docs
- `BACKLOG.md` — deploy steps, open items, dated log.
