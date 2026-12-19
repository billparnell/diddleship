# Backlog

## Now
- [ ] Browser check of the UI at 375px (two tabs) — blocked 2026-12-18: Chrome
      extension not connected. Server side already verified (unit + socket e2e).
- [ ] First Railway deploy (steps below), then turn on Serverless.
- [ ] Play a full game on two devices against the Railway URL.

## Next
- [ ] Custom domain `diddleship.parnellprojects.com` (Cloudflare CNAME, proxied; SSL Full (strict)). No code change needed — no host allowlist, socket uses same origin. Verify with `curl -sI https://diddleship.parnellprojects.com | grep -i "server\|cf-ray"`.
- [ ] Rename in UI/README/Cargo — don't use "Battleship" publicly (Hasbro trademark).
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
