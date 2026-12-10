# AGENTS.md

Rules for any agent working in this repository. The internal standard is English.

## What the project is

retro-hub is a self-hosted ROM server with a Windows client: ROMs live only on the server, the client auto-installs emulators and downloads the ROM into a local cache on Play. Scope and decisions are in `docs/PRD.md` — read it before changing direction.

| Folder | What it is |
|---|---|
| `core/` | Shared types between server and client (`retro-hub-core`). |
| `server/` | axum + SQLite server (`retro-hub-server`): library, admin panel, ROM download. |
| `client/` | Windows Tauri client: `src/` is the frontend, `src-tauri/` the Rust shell. |

## How to behave

- Read-only by default; change only what the task asks. Smallest change that solves it; copy the pattern around you.
- Never commit, push or create branches unless asked. Never push to `main` directly; branches are `feat/`, `fix/` or `chore/` from `main`, PRs reference the issue (`Closes #n`).
- Stay inside the repository. Never read, send or write secrets (tokens, API keys for metadata services) or files outside the repository.
- Verify before claiming: run the checks and quote real output. "It compiles" is not proof. Say what was searched and what was not checked.
- Conventional Commits in English; agent commits end with the attribution trailer the environment indicates.

## Commands

```bash
cargo test            # core + server (default workspace members)
cargo clippy --workspace --exclude retro-hub-client --all-targets -- -D warnings
cargo fmt --all --check
```

The client needs Windows + WebView2 (CI's Windows job builds and tests it); on other platforms `cargo test`/`clippy` exclude it via `default-members`.

## Workflow

GitHub issues are the backlog (with `type:`/`risk:`/`prio:` labels); PRs are the changes, merged by squash after green CI (fmt, clippy, test, cargo-deny, gitleaks) and review by risk. lefthook runs gitleaks on commit and `cargo test` on push (`lefthook install`).
