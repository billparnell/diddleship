# Diddleship — tech & design

## Architecture
One Railway service, one Docker image (root `Dockerfile`, three stages):
1. `node:20-alpine` builds the SvelteKit static site (`app/` → `app/build`).
2. `rust:1.100.1-alpine` builds the server (`cargo build --locked --release`).
3. `alpine` runtime: `/bin/server` + static files at `/srv/static` (`STATIC_DIR`).

The Rust server (Axum 0.7 + socketioxide 0.14) does both jobs on one port:
the socket.io layer handles `/socket.io/`; everything else falls through to
`static_files` in `src/main.rs`. The client connects to its own origin
(`window.location.origin`), so no host is hardcoded anywhere.

**Why:** upstream split the client (GitHub Pages) from the server (Azure) with
the server URL hardcoded in the client. One service means one deploy, one
domain, no CORS, and nothing to change when the domain changes.

**Why a hand-written static handler, not `tower-http::ServeDir`:** when it was
written, Rust wasn't installed locally and the `fs` feature would have changed
`Cargo.lock` (the build uses `--locked`). It's 40 lines: rejects `..`/`\`
segments, doesn't percent-decode (so `%2e%2e` is a literal name), strips leading
slashes, sets content types, and caches `_app/immutable/*` forever. Swapping to
`ServeDir` is now possible but not needed.

## State: in memory, no database
`src/game.rs` holds a `Store { rooms, players }` behind `Arc<Mutex<_>>`.
All methods are synchronous; handlers lock, call, and drop the guard in one
statement. **Never hold the lock across `.await`** (the compiler rejects it
inside socket handlers anyway, because the guard isn't `Send`).

**Why:** upstream used Postgres but ran `DELETE FROM players` on every boot, so
nothing outlived a restart. Dropping it removed a ~$1–1.50/month always-on
database and made the server idle at ~4 MB RSS. Trade-off, accepted: a deploy
or restart (or Serverless sleep — only after 10 min with no traffic, and an open
game tab keeps it awake) ends games in progress.

Limits: `ABANDONED_TTL` = 3h (disconnected seats held for reconnect, then
pruned every 10 min); `MAX_ROOMS` = 1000 (at the cap, rooms whose players have
all disconnected are evicted first).

## Socket protocol (Ready protocol, Phase 1 — 2026-12-18)
Client → server: `create`, `join(code)`, `attack([i, j])`, `leave`,
`ready(board)` and `unready`. Both `ready`/`unready` take a socket.io ack and get
`{ok: true}` or `{ok: false, error: "<plain words>"}` (`game::Error::plain`).
Connect auth: `{ session: <seat token> }`.

Server → client: `session(token)` (to that socket only), `update-room {room,
users}`, `ready-state {room, you, opponent}` (sent to each player with their own
flags, on create, join, reconnect, every ready/unready, and when the opponent
leaves or drops — a disconnected opponent is reported as **not ready**, the
same test `try_start` uses, so the screen never says "both ready" while the
game can't start), `placement-restore {board | null, ready}` (to a player who
reconnects before the game starts), `turnover(socketId)`, `attacked {by, at,
hit, sunk, game_over}`, `restore {turn, player, opponent, gameover}` (reconnect
during/after a game). Join/create failures are only logged (no client message yet).

**Start rule** (`Store::try_start`, checked after every ready change and on
reconnect): both seats filled, both players connected (not abandoned), both
ready with a valid board, status Waiting. Seat 2 (the joiner) moves first.
`ready` is allowed alone in a room (Ready while waiting for your friend).
`unready` keeps the stored board so a refresh mid-edit restores the layout;
both are refused with "The game has already started." once play begins.

Why per-player `{you, opponent}` rather than a seat array: the client doesn't
know its seat number and socket ids are the only other handle, so this needs no
extra client bookkeeping.

**Client placement (Phase 2, 2026-12-19).** Rules live in
`app/src/lib/fleet.ts` (pure functions, no Svelte): the fleet is a list of
`Ship {len, row, col, horizontal}` (row/col = top/left end) and the grid is
drawn from it (`gridOf`). `fits(ships, ship, skip)` → `ok | edge | touch`
uses `isOverlapping` with the moving ship left out — the same no-touching
rule as the server. `fleetFromGrid` reads ships back out of a grid ('s' and
'h' both count), used for `placement-restore` and mid-game `restore`, so a
rematch after a refresh still knows the layout.
`State` (`state.svelte.ts`): `selected` ship index, `message` (plain-words
feedback), `tapOwnBoard` (tap a ship = pick up / put down; tap empty =
move top/left end there), `turnSelected` (rotates in place, slides back on
if it would hang off the edge), `shuffle`, `lockIn` (`ready`, only with a
room), `changeShips` (`unready`), `status()` (the top line, from `phase` +
ready flags). Editing is allowed while `hasNotStarted() && !ready`.
- **Layout survives refresh:** the server only stores a board on `ready`, so
  every redraw also saves it in sessionStorage (`layout`, per tab, like the
  token). On `placement-restore`, the server's board wins only if `ready`.
- **Rematch:** a `ready-state` with `you: false` while `phase == gameover`
  means a rematch began — redraw from the kept ships, fresh opponent board.

Rules: a hit keeps the turn, a miss passes it; the joiner moves first; the game
ends when a fleet is gone; rejoining a finished room you were in = rematch
(boards **and ready flags** cleared, status back to waiting).

## Security model (from the 2026-12-18 review)
- **Seat token, not socket id.** Each seat gets a 128-bit random token
  (`rand::thread_rng`, a CSPRNG), sent only to that socket. Reconnect compares
  it in constant time. Socket ids are broadcast in `turnover`/`attacked`, so
  upstream's "session = old socket id" let the opponent take your seat and read
  your ships.
- **No seat takeover by room code** (upstream allowed it for abandoned seats).
- **Board validation** (`Board::is_valid_fleet`): exactly 5,4,3,3,2; straight;
  no touching including diagonals; only `e`/`s` cells. Same rule as the
  client's placement (`isOverlapping`), checked by a 1000-board test.
- A game starts only when both players are ready with validated boards. Tokens are never logged.
- Not covered: per-IP limits (bots that stay connected can hold the room cap).

## Visual system (inherited Tailwind/daisyUI, aligned to house rules at 375px)
Tailwind 3 + daisyUI 4 (dark theme by default), lucide icons. Phase 0
(2026-12-18) brought the phone layout in line with the house rules:
- Body text 18px (`text-lg` on the page root). Every control outside the grid
  is 56px tall (`h-14 min-h-14` on daisyUI `.btn`, since `.btn` defaults to 48px).
- The top row stacks on phones: status pill on its own line, then code / player
  count / Leave. Leave is always on screen (`main` keeps `overflow-hidden`).
- During play the opponent's board (the one you tap) is ordered first on phones
  (`order-first md:order-none`); before the game your own board comes first.
  Side by side from `md` up, as upstream.
- Board cells are ~28px at 375px — a 10×10 grid can't reach 56px, accepted.
  The whole cell is the button; the opponent board shows a pressed state
  (`active:brightness-75` + ring) and uses `touch-manipulation` (no double-tap zoom).
- Status wording (`State.status()`): "Place your ships, then create or join a
  room" / "Place your ships, then tap Ready" / "Waiting for your friend to
  join" / "Waiting for your friend to get ready" / "Your turn — tap a square
  to fire" / "Their turn" / "Game over".
- Placement controls under your board: one hint line, **Shuffle** + **Turn**
  (two columns), **Ready** (full width, `btn-success`, only once in a room);
  while Ready, a single **Change ships** (`btn-outline`). Feedback line in
  `text-warning` with `role=status`. The selected ship's squares are
  `bg-warning` with a ring (Board's `selected` prop); your board gets the
  pressed state only while you can edit (`tappable` prop).
- Button heights: daisyUI's button-pop animation scales buttons to 95% and
  stalls in background headless tabs, which read as 53px. Layout height is
  56px; `ui-375.mjs` measures `offsetHeight` (2026-12-19).
- Auto-marked misses (upstream): after a hit, the 4 diagonal neighbours are
  set to miss, because the fleet rule forbids ships touching even at corners.
  After a sink, the ring around the ship is set to miss too. Server:
  `Board::mark_redundant` (restore); client: `attacked` handler. They render
  the same as real misses. Kept as is (decided 2026-12-18): it follows from
  the no-touching rule. If it confuses players, give them a lighter look.
- Not yet tokenized: colours are daisyUI theme classes, no `theme.css`.

## Testing
- `cargo test` — store and board rules (18 tests).
- `node scripts/e2e.mjs [url]` — two real socket clients: game flow, reconnect,
  rematch, the Ready protocol (acks, unready, refresh restore), and the
  three review attacks (25 steps). Run against `cargo run --release`
  locally and against the live URL after a deploy.
- `node scripts/ui-375.mjs [url] [dir]` — two-tab headless game at 375px with
  layout audit + screenshots (needs headless Chrome on port 9333).
- UI at 375px without the Chrome extension: headless Chrome over DevTools,
  per PLAYBOOK "Verifying without the Chrome extension".
