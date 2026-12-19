# Battleship Online

Play the classic game of Battleship against your friends online! Each player will take turns guessing the location of the other player's ships. The first player to sink all of the other player's ships wins!

Dark mode             |  Light mode
:-------------------------:|:-------------------------:
![](demo/1.png)  |  ![](demo/2.png)

## Development Guide

The client is built using SvelteKit (static site) and the server uses Axum (Rust). They communicate over Socket.io (WebSockets). Game state is kept in memory on the server; there is no database, and a restart ends any games in progress.

- Client dev server: `npm run dev` inside `app` (connects to `ws://localhost:3000`).
- Server: `cargo run` from the repo root (listens on `$PORT`, default 3000). Tests: `cargo test`.
- Production-style local run: `cd app && npm run build`, then `cargo run --release`; the server serves `app/build` at http://localhost:3000.
- Deploy: the root `Dockerfile` builds client and server into one image (used by Railway).
