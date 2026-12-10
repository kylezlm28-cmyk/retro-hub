# retro-hub

Self-hosted ROM server in Rust (axum + SQLite) that keeps the ROM library on the server only.
A native Windows client (Tauri) installs the emulators, downloads a ROM into a local cache on Play, and launches the game.
A web admin panel configures the library and which ROMs each machine gets.
ROMs are the owner's own; nothing is downloaded from external sources.
Scope, decisions and risks live in [docs/PRD.md](docs/PRD.md); agent rules in [AGENTS.md](AGENTS.md).
