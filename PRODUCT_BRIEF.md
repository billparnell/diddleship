# Diddleship — product brief

## What it is
A two-player, online ship-hunting game for friends and family. One person
creates a room and shares a 4-character code; the other joins; each hides a
fleet on a 10×10 grid and they take turns firing. A hit earns another shot.
Live at https://diddleship.parnellprojects.com.

Forked from sparshg/battleship (MIT) and kept on its stack (Rust + SvelteKit).

## Who it's for
Friends and family sharing a code by text. Phones first (iPhone 13 mini is the
test device). Players skew older and non-technical: big controls, plain words.

## Out of scope (for now)
Accounts, play against the computer, chat, public lobbies/matchmaking, stats.

## Decisions
- 2026-12-18 — Keep the original Rust/Svelte stack rather than rebuild in Django;
  one Railway service, Serverless (sleeps when idle).
- 2026-12-18 — No database: game state lives in server memory. A restart or
  deploy ends games in progress.
- 2026-12-18 — Reconnect only with a per-seat secret token; no taking a seat by
  room code. Refreshing keeps your seat; **closing the tab gives it up.**
- 2026-12-18 — Name: Diddleship (not "Battleship", a Hasbro trademark).
- 2026-12-18 — Ship placement: **tap to move** (tap a ship, tap a square, "Turn"
  to rotate, "Shuffle" for a random layout) — not drag-and-drop, which is too
  fiddly on ~30px cells. Ships lock with a **Ready** button; the game starts when
  both players are Ready. See BACKLOG.md "Placement + Ready".
- 2026-12-18 — Inviting: a **Share** button sends a join link
  (`/?room=ABCD`) through the phone's share sheet; opening it joins the room.
  Typing the code still works.
