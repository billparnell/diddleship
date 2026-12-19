# diddleship

Fork of sparshg/battleship (MIT): two-player online ship-hunting game. Kept on
its original stack, deployed to Railway as one service.

## Stack
- `src/` Rust server: Axum 0.7 + socketioxide (Socket.IO) + sqlx/Postgres.
  `main.rs` = socket events + static file fallback; `game.rs` = DB/game logic;
  `board.rs` = board validation.
- `app/` SvelteKit 5 static build (Tailwind + daisyUI). Socket client in
  `app/src/lib/state.svelte.ts` (dev → `ws://localhost:3000`, prod → same origin).
- `migrations/` run automatically on server start. Server also runs
  `DELETE FROM players` on start — every deploy/restart ends live games.

## Env vars
- `DATABASE_URL` (required) — its own database; migrations create generic
  tables (`rooms`, `players`) and a `STAT` enum, so never share a database.
- `PORT` (Railway injects; default 3000), `STATIC_DIR` (set in Dockerfile).

## Gotchas
- Changing any `sqlx::query!` requires regenerating `.sqlx/`
  (`cargo sqlx prepare`) or the offline Docker build fails.
- Adding Cargo deps/features requires updating `Cargo.lock` locally (build uses `--locked`).
- No Rust or Docker installed locally (as of 2026-12-18); frontend builds with
  `cd app && npm ci && npm run build`.

## Docs
- `BACKLOG.md` — deploy steps, open items, dated log.
