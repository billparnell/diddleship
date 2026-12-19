# Backlog

## Now
- [ ] First Railway deploy (steps below). First build is also the first
      compile of the server changes — paste the build log if it fails.
- [ ] Play a full game on two devices against the Railway URL; check at 375px.

## Next
- [ ] Custom domain via Cloudflare (PLAYBOOK.md).
- [ ] Rename in UI/README/Cargo — don't use "Battleship" publicly (Hasbro trademark).
- [ ] `/security-review` before sharing publicly (room create/join is an open write endpoint, no throttling).
- [ ] Review mobile tap targets on the boards (10×10 grid at 375px ≈ 33px cells).

## Railway deploy steps
1. Push `main` (manual).
2. Railway → the project that should host it → **+ New → GitHub Repo → diddleship**.
   Railway uses the root `Dockerfile` automatically.
3. Database — its own database, not shared tables (see CLAUDE.md).
4. Game service → **Variables** → `DATABASE_URL` pointing at that database.
5. Game service → **Settings → Networking → Generate Domain**.
6. Watch **Deployments → Build Logs**; Rust compile takes several minutes.

## Log
- 2026-12-18 — Forked. Made it a single Railway service (server serves static
  build, binds $PORT, frontend uses same origin, Dockerfile builds both).
  Removed upstream Azure/Pages workflows. Not compiled locally — no Rust/Docker.
