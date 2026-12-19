# Backlog

## Now — Placement + Ready (decided 2026-12-18, see PRODUCT_BRIEF.md)
Do one phase per session, in order. Each ends green (`cargo test`,
`node scripts/e2e.mjs` against a local server, `cd app && npm run build`),
then commit.

- [ ] **Phase 1 — Server: Ready protocol** (`src/game.rs`, `src/main.rs`)
  - Replace the server-initiated `upload` ack (`begin_game`) with a client
    `ready` event carrying the board, answered by a socket.io ack
    `{ok: true}` or `{ok: false, error: "<plain words>"}` (e.g. invalid fleet).
  - `unready` event: un-locks your ships; only allowed before the game starts.
  - `Player` gets `ready: bool`. Store methods roughly: `set_ready(sid, board)
    -> Result<bool /* both ready */>`, `set_unready(sid)`, `ready_state(code)`.
  - Broadcast `ready-state` `{room, ready: [seat1, seat2]}` or per-player
    `{you, opponent}` on every change, on join, and on reconnect.
  - Start when both seats are filled and both ready and status is Waiting.
    First move: the player who joined (seat 2), same as today.
  - Reconnect before the start: send the player's stored board (if any) and
    ready flags back (e.g. a `placement-restore` event) so their layout survives
    a refresh. Opponent leaving clears nothing else (their record is removed).
  - Rematch (rejoin a finished room): clear boards **and** ready flags.
  - Tests in `game.rs`: ready/unready, invalid board rejected, start only when
    both ready, unready refused after start, rematch resets ready, reconnect
    keeps board + ready. Update `scripts/e2e.mjs`: clients send `ready` instead
    of answering `upload`.
- [ ] **Phase 2 — Client: tap-to-move placement + Ready button** (`app/src/lib/`)
  - Track ships as `{len, row, col, horizontal}`; derive the grid from them.
  - Tap any cell of a ship → selected (highlight). Tap an empty cell → move the
    selected ship so its top/left end is there. "Turn" rotates the selected ship
    in place. Reuse `isOverlapping` (ignoring the ship being moved) — refuse bad
    spots with a plain message like "Ships can't touch — try another square."
  - Buttons ≥56px tall: **Shuffle**, **Turn**, **Ready** (becomes **Change
    ships** while ready, which sends `unready`).
  - Editing allowed until you're Ready or the game starts. Ready needs a room
    (you can be Ready while waiting for your friend).
  - Status line in plain words: "Place your ships, then tap Ready" /
    "Waiting for your friend to get ready" / "Your turn" / "Their turn".
  - Rematch starts from your previous layout.
- [ ] **Phase 3 — Verify + ship.** Drive it in a real browser at 375px with two
  tabs (Chrome extension needed — it wasn't connected on 2026-12-18): place,
  turn, refuse a bad spot, Ready/Change ships, full game, refresh mid-setup,
  rematch. Fix what's found, push, run `node scripts/e2e.mjs
  https://diddleship.parnellprojects.com`.

- [ ] **Phase 4 — Share a join link instead of a code** (client only; requested 2026-12-18)
  - In a room, show a big **Share** button (≥56px) next to the code. It calls
    `navigator.share({ title: 'Diddleship', text: 'Come play Diddleship with me!',
    url })` — the iPhone share sheet (Messages, email…). If `navigator.share`
    isn't available (most desktops), copy the link and show "Link copied".
  - Link format: `https://diddleship.parnellprojects.com/?room=ABCD` — a query
    string, so it works with the static build and needs no server change.
    Build it from `window.location.origin`, never a hardcoded host.
  - On page load, if `?room=` is present: join that room automatically (the
    friend lands in the room, places ships, taps Ready), then remove the
    parameter with `history.replaceState` so a later refresh or "Leave" doesn't
    re-join.
  - If the room is full, finished or doesn't exist, say so in plain words
    ("That game is full or has ended — ask for a new link"). Needs a server
    reply for join failures (today they're only logged) — this also closes the
    "Create/join failures give no message" item below.
  - Keep the typed-code path working for people who'd rather read it out.
  - Nice to have: Open Graph `<meta>` tags (title, description, image) in
    `app/src/app.html` so the link shows a preview card in Messages.
  - Verify at 375px: share sheet fallback on desktop, opening the link in a
    second tab joins the room, refresh after joining keeps the seat.

## Also open
- [ ] Browser check of the current UI at 375px — folded into Phase 3.
- [ ] Serverless: confirm memory hits zero when idle (service → Metrics).
- [ ] Play a full game on two real devices against the live site.

## Next
- [x] Live at https://diddleship.parnellprojects.com (2026-12-18) — proxied (`server: cloudflare`, `cf-ray`); 13-step socket e2e passes against it.
- [x] Renamed to Diddleship in UI, page title, README, Cargo and Dockerfile (2026-12-18).
- [x] `/security-review` + `/code-review` (2026-12-18) — findings fixed, see log.
- [ ] No per-IP limit: bots that *stay connected* can still hold the 1000-room cap.
      Fine for friends-and-family; revisit before wide sharing (Cloudflare rate rule?).
- [ ] Review mobile tap targets on the boards (10×10 grid at 375px ≈ 33px cells).
- [ ] Create/join failures (room cap, bad code, room full) give no message in the UI — server only logs.
- [ ] If an idle open tab keeps the service awake, disconnect the socket after a few minutes hidden.

## Railway deploy steps
1. Push `main` (manual).
2. Railway → project → **+ New → GitHub Repo → diddleship**. Uses the root `Dockerfile`.
   No database and no variables needed (`PORT` is injected).
3. **Settings → Networking → Generate Domain** (port 3000 if asked).
4. Watch **Deployments → Build Logs** (Rust release build: several minutes).
5. **Settings → Serverless** (a.k.a. App Sleeping) → on. Check Metrics next day
   for memory dropping to zero when idle.

## Log
- 2026-12-18 — Forked. Made it a single Railway service (server serves static
  build, binds $PORT, frontend uses same origin, Dockerfile builds both).
  Removed upstream Azure/Pages workflows. Not compiled locally — no Rust/Docker.
- 2026-12-18 — Replaced Postgres with in-memory state (`game.rs` Store), removed
  sqlx/migrations/compose. Added 3h abandoned-seat pruning and a 1000-room cap.
  Fixed upstream crashes (refresh while waiting, out-of-range shots, missing
  boards). 11 unit tests + 12-step socket e2e pass; server RSS ≈ 4 MB.
- 2026-12-18 — Security/code review fixes: per-seat secret reconnect token
  (socket ids were usable to hijack the opponent's seat and see their ships);
  removed seat takeover by room code; server-side fleet validation; game starts
  only with both boards (was: could start and hang); reconnect before start
  re-runs setup; rematch clears old boards; room cap evicts fully-abandoned
  rooms. 14 unit tests + 13-step socket e2e (incl. the attacks) pass.
  Behavior change: closing the tab gives up your seat.
- 2026-12-18 — Deployed to Railway (Dockerfile, PORT=3000, Serverless) and
  attached diddleship.parnellprojects.com via Cloudflare (proxied). Socket e2e
  green on the live domain. UI not yet eyeballed at 375px.
- 2026-12-18 — Renamed to Diddleship. Decided ship placement: tap-to-move +
  Ready button (phases above). Moved the socket e2e test into
  `scripts/e2e.mjs` (passes against the live site). Added PRODUCT_BRIEF.md.
- 2026-12-18 — Added Phase 4: Share button with a join link (`?room=ABCD`).
