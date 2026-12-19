# Backlog

## Where we are (2026-12-19)
- **App:** live at https://diddleship.parnellprojects.com (Railway, Dockerfile,
  `PORT=3000`, Serverless; Cloudflare proxied). Game works end to end: socket
  e2e passes on the live site, and a headless-Chrome run at 375px played a game.
- **Live build** includes the Diddleship rename (page title verified
  2026-12-18). Unpushed (code-reviewed 2026-12-19, finding fixed): docs commits + Phase 0 (375px layout fixes — a
  UI change; pushing redeploys) + Phase 1 (Ready protocol; safe to push alone —
  the interim client auto-readies, so play works exactly as before) +
  **Phase 2 (2026-12-19: tap-to-move placement + Ready button — players now
  must tap Ready, so pushing changes how a game starts).** Phase 3 is the
  ship check; consider pushing after it rather than before.
- **Waiting on Bill:** (1) push `main`, then (Claude, next session) run
  `node scripts/e2e.mjs https://diddleship.parnellprojects.com` once Railway
  has redeployed — the e2e now tests `ready`, so it **fails against the old
  live build** until the push lands; that's expected, not a regression;
  (2) Railway → diddleship → Metrics, confirm memory drops to zero when idle
  (Serverless); (3) a real game on two phones.
- **Next task:** Phase 3 below (verify + ship). Phases 0–2 done.


## Now
Do one phase per session, in order. Each ends green (`cargo test`,
`node scripts/e2e.mjs` against a local server, `cd app && npm run build`),
then commit. Check UI at 375px — headless Chrome works without the extension
(PLAYBOOK "Verifying without the Chrome extension"); a working driver script
pattern: two CDP targets, `Emulation.setDeviceMetricsOverride` 375×812, click
"Create Room" in one, type the code + "Join Room" in the other. Ready-made:
`node scripts/ui-375.mjs [url] [screenshot-dir]` plays a full game and audits
the layout (update its selectors when Phase 2 changes the setup screen).

- [x] **Phase 0 — 375px layout fixes** — done 2026-12-18, see log (found 2026-12-18 by headless Chrome on
  the live site; `app/src/routes/+page.svelte`, `app/src/lib/*.svelte`)
  - **Bug:** the top row (status pill + code + player count + red Leave) is
    wider than 375px; Leave is cut off at the right edge and `main` has
    `overflow-hidden`, so mid-game there's no reachable Leave. Let it wrap or
    stack (status on its own line, controls below).
  - Buttons are 48px → ≥56px (Create Room, Join Room, code input, Leave,
    copy). Body text 16px → ≥18px.
  - During play, show the opponent's board (the one you tap) first / on top,
    or shrink your own board, so firing doesn't need a scroll each turn.
  - Status wording: "Waiting for opponent" during play means "Their turn" —
    say that; "Make a guess" → "Your turn — tap a square to fire".
  - Footer still reads "© 2024 … All rights reserved" (upstream's line) —
    replace with something plain, e.g. "Diddleship".
  - Board cells are ~25px; a 10×10 grid can't reach 56px at 375px. Accept, but
    keep the whole cell tappable and add a clear pressed/selected state.

**Placement + Ready** (decided 2026-12-18, see PRODUCT_BRIEF.md):

- [x] **Phase 1 — Server: Ready protocol** — done 2026-12-18, see log and
  TECH_DESIGN "Socket protocol" (`src/game.rs`, `src/main.rs`)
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
- [x] **Phase 2 — Client: tap-to-move placement + Ready button** — done
  2026-12-19, see log and TECH_DESIGN "Client placement" (`app/src/lib/`)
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
  - Remove the interim auto-ready in `state.svelte.ts` (`ready-state`
    handler) — the button replaces it. Use `ready`/`opponentReady` (already
    `$state`) and `placement-restore` (board may be null) for the status line.
  - Fix while here: `phase = this.turn ? …` treats -1 as truthy (see log).
  - The 375px audit measures the `h-14` buttons (Create/Join/Leave/copy) at
    53px, not 56 — check why when the new buttons go in.
- [ ] **Phase 3 — Verify + ship.** `node scripts/ui-375.mjs` already drives
  place, refused spot, Turn, Ready/Change ships, refresh mid-setup and while
  Ready, full game, rematch (22 checks, all pass locally 2026-12-19). Still to
  do by eye: Turn near an edge (slides back on), "Turn" with nothing picked,
  the opponent's view when *they* tap Play Again mid-read of the result,
  and a light-theme (cupcake) look at the yellow selected ship. Then Bill
  pushes; run `node scripts/e2e.mjs https://diddleship.parnellprojects.com`
  and `node scripts/ui-375.mjs https://diddleship.parnellprojects.com/`.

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
- [x] Browser check of the current UI at 375px — done 2026-12-18 (headless
      Chrome, live site); findings became Phase 0.
- [ ] Serverless: confirm memory hits zero when idle (service → Metrics).
- [ ] Play a full game on two real devices against the live site.
- [x] **Auto-marked squares around a hit — keep as is** (decided 2026-12-18).
      Bill asked why purple squares appear diagonally after a hit. It's
      upstream behavior: ships can't touch, even at corners, so those squares
      can't hold a ship and are marked as misses. Once the rule was explained,
      Bill was fine with it. No change. If players get confused later, the fix
      is a lighter "can't be here" look (a new cell type, client-only).

## Next
- [x] Live at https://diddleship.parnellprojects.com (2026-12-18) — proxied (`server: cloudflare`, `cf-ray`); 13-step socket e2e passes against it.
- [x] Renamed to Diddleship in UI, page title, README, Cargo and Dockerfile (2026-12-18).
- [x] `/security-review` + `/code-review` (2026-12-18) — findings fixed, see log.
- [ ] No per-IP limit: bots that *stay connected* can still hold the 1000-room cap.
      Fine for friends-and-family; revisit before wide sharing (Cloudflare rate rule?).
- [ ] Create/join failures (room cap, bad code, room full) give no message in the UI — server only logs.
- [ ] If an idle open tab keeps the service awake, disconnect the socket after a few minutes hidden.

## Railway deploy steps
1. Push `main` (manual).
2. Railway → project → **+ New → GitHub Repo → diddleship**. Uses the root `Dockerfile`.
   No database. One variable: `PORT=3000` (pins the port so the domain's target
   port matches what the app listens on).
3. **Settings → Networking → Generate Domain** (port 3000).
4. Watch **Deployments → Build Logs** (Rust release build: several minutes).
5. **Settings → Serverless** (a.k.a. App Sleeping) → on. Check Metrics next day
   for memory dropping to zero when idle.

## Log
- 2026-12-19 — **Phase 2 done** (client placement + Ready). New
  `app/src/lib/fleet.ts` (pure rules: ships as `{len,row,col,horizontal}`,
  `fits`, `isOverlapping`, `randomFleet`, `fleetFromGrid`); `state.svelte.ts`
  gains tap/turn/shuffle/lockIn/changeShips + `status()`; interim auto-ready
  removed; `-1`-is-truthy `phase` bug fixed (turnover + restore), and
  `attacked` now keeps `phase` current. Calls made in the spirit of the brief:
  pre-room status "Place your ships, then create or join a room"; Ready
  alone shows "Waiting for your friend to join"; Turn slides a ship back on
  the board instead of refusing at an edge. **Found while verifying:** the
  server only stores a board on Ready, so an un-readied layout was lost on
  refresh → layout now also kept in sessionStorage (server board wins when
  Ready). **The 53px buttons:** layout height is 56; daisyUI's button-pop
  scale animation stalls in background headless tabs, so the audit now uses
  `offsetHeight`. **e2e flake fixed:** the first hit waited only for A's copy
  of `attacked`; a late copy at B shifted later checks by one event — now
  waits for both (6/6 runs pass). Green: 18 cargo tests, e2e, svelte-check,
  ESLint, build, `ui-375.mjs` 22/22 with no console errors. Prettier reformat
  of `state.svelte.ts` committed separately.
- 2026-12-19 (wrap) — `/code-review` of Phases 0–1 found one bug, fixed:
  `ready_state` reported a *disconnected* opponent as ready (only Leave
  cleared it), so a waiting player would see "both ready" with no start.
  Now dropped = not ready, back = ready again. 18 unit tests + 25-step local
  e2e green; client untouched. Tree clean. Next: `/clear`, then `/next` →
  Phase 2.
- 2026-12-18 (wrap) — Phase 1 committed (`4573725`), unpushed. Tree clean,
  18 unit tests green. Nothing parked. Next: Phase 2. Shell note: `cargo` may
  not be on PATH in Claude's shell — use `~/.cargo/bin/cargo`.
- 2026-12-18 — Phase 1 done: Ready protocol on the server. `ready(board)` /
  `unready` with `{ok}` / `{ok:false,error}` acks, `ready-state {room, you,
  opponent}` per player, `placement-restore` on refresh before the start,
  `Store::try_start` (both seated, connected, ready; seat 2 first). Removed
  the server-initiated `upload`. Rematch clears ready flags. Interim client
  auto-readies so play is unchanged until Phase 2. Fixed a clippy lint in
  `board.rs` (new Rust's `manual_contains`, would have failed CI). Verified:
  18 unit tests, clippy, fmt, svelte-check, build, 22-step local socket e2e,
  two-tab headless game at 375px (no console errors, no sideways scroll).
- 2026-12-18 — Decided: keep the auto-marked misses around hits unchanged.
- 2026-12-18 (wrap) — Phase 0 committed (`6487132`), unpushed. Saved the
  375px two-tab driver as `scripts/ui-375.mjs`. Logged the "auto-marked
  squares" question for Bill. 14 unit tests green.
- 2026-12-18 — Phase 0 done: top row stacks at 375px (Leave always
  reachable), 56px controls, 18px body text, opponent's board on top during
  play, "Your turn — tap a square to fire" / "Their turn" / "Game over",
  footer "Diddleship", pressed state on target cells. Also made `gameState`
  `$state` (Leave replaces it; ESLint flagged it once a `$derived` read it).
  Verified: 14 unit tests, ESLint, build, local socket e2e, and a full
  two-tab headless game at 375px (no sideways scroll, no console errors).
  Noticed, not fixed: `state.svelte.ts` sets `phase` with `this.turn ? …`,
  and -1 is truthy, so `phase` reads 'selfturn' on their turn too. Nothing in
  the UI reads selfturn/otherturn today; fix it in Phase 2 when the status
  line moves to phase.
- 2026-12-18 (wrap) — Ran the 375px check with headless Chrome on the live
  site (it had been wrongly marked blocked — the PLAYBOOK already covers
  no-extension checks). Game plays; layout issues logged as Phase 0. Added
  TECH_DESIGN.md. All green: 14 unit tests, fmt, ESLint, build, local e2e.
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
