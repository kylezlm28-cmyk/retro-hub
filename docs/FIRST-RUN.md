# First run (Windows test build)

For the first hands-on test: one Windows PC, the server and the
client on the same machine, one Xbox 360 game, Xenia Canary
installed by hand.

> **Unverified yet:** this test build has not been run on a real
> Windows install, and no real Xenia launch has been tried. The
> steps below follow the code as written; expect to report back
> what actually happens. See "If something fails".

## What you get

From the GitHub release (or the workflow artifact named
`retro-hub-windows-test`):

| File | What it is |
|---|---|
| `Retro Hub_...-setup.exe` | Client installer (NSIS). WebView2: the bootstrapper is embedded; on a PC without WebView2 the installer downloads it (needs internet once). |
| `retro-hub-server.exe` | The game library server. No installer. |
| `SHA256SUMS.txt` | SHA-256 checksums. Verify before running: `Get-FileHash <file> -Algorithm SHA256` in PowerShell and compare. |

## 1. Start the server

Open PowerShell in a folder where you will keep the library and
the server database, for example `C:\retro-hub`:

```powershell
cd C:\retro-hub
mkdir library\xbox360
$env:RETRO_HUB_TOKEN = "choose-a-long-random-token"
.\retro-hub-server.exe
```

Environment variables the server reads:

| Variable | Default | Meaning |
|---|---|---|
| `RETRO_HUB_TOKEN` | *(unset)* | Bearer token the client must send to download games. **Without it, downloads are disabled** (HTTP 503) and Play will fail. Keep the same value for the client's token setting. |
| `RETRO_HUB_LIBRARY_DIR` | `library` | Folder scanned at startup (relative to where you run the exe). |
| `PORT` | `3000` | Port on `http://127.0.0.1:3000`. |
| `DATABASE_URL` | `sqlite://retro-hub.db?mode=rwc` | SQLite database file, created on first run next to where you run the exe. Delete it to force a full rescan/hash. |

You should see `retro-hub-server listening on http://127.0.0.1:3000`
and a `library scan of library: ...` line. Quick check in another
PowerShell: `Invoke-RestMethod http://127.0.0.1:3000/health`
should answer `status: ok`.

**First-test limit:** the server binds `127.0.0.1` only, so the
client must run on the same PC. A second PC on the LAN cannot
reach it yet. Also, the token travels over plain HTTP on
localhost; do not expose this server beyond your own machine.

## 2. Lay out one Xbox 360 game

Restart the server after changing the library (it scans at
startup). Any of these layouts works:

```text
library\xbox360\MyGame.iso                <- disc image, one file
library\xbox360\MyGame\default.xex       <- extracted game folder
library\xbox360\MyGame\12345678.data\Data0000   <- GOD package
                                            (Data0000, Data0001, ...)
```

For folder games, `default.xex` (or the `Data####` files) must be
directly inside the game folder, not nested deeper. Files of
several GB are fine: hashing is deferred for large files and runs
on the first download, and downloads stream to disk, never into
memory. Symlinks inside the library are skipped.

## 3. Install Xenia Canary

Install [Xenia Canary](https://github.com/xenia-project/xenia-canary/releases)
by hand (auto-install is a later issue) and note the path of
`xenia_canary.exe`. Runs are launched from Xenia's own folder, so
it finds its `xenia.config.toml` beside the exe.

## 4. Install and configure the client

1. Run the `Retro Hub ...-setup.exe` installer.
2. Open Retro Hub. In **Settings**:
   - **Server URL:** `http://127.0.0.1:3000` (default).
   - **Token:** the same value as `RETRO_HUB_TOKEN` above. It is
     stored plain-text in the client's local config file and only
     ever sent as an `Authorization: Bearer` header; the app never
     shows it back (blank field = keep the saved token).
   - **Xenia executable:** full path to `xenia_canary.exe`.
   - **Cache limit (MiB):** default `20480` (~20 GiB); `0` means
     unlimited. Downloaded games live in the app cache folder
     (shown under Settings); oldest games are evicted past the
     limit. Xbox 360 games are several GB each.
3. Click **Save settings**, then **Refresh**.

## 5. Play

Click **Play** on a game. The client fetches the manifest,
downloads each file into the cache with resume (an interrupted
download continues where it stopped), verifies the SHA-256 of
everything downloaded, and only then launches Xenia with the game
path (`default.xex` for folder games, the `.iso` for disc images).
Progress is shown while downloading. A file whose hash does not
match is thrown away with the game's cache folder, so the next
Play downloads it clean.

## If something fails

| Symptom | Check |
|---|---|
| Client: "Could not load the library" | Server running? `http://127.0.0.1:3000/health` answering? Server URL in Settings exactly `http://127.0.0.1:3000`? Remember: same PC only for now. |
| Game list empty | Server console's `library scan` line; library layout in step 2; you restarted the server after adding files; `RETRO_HUB_LIBRARY_DIR` points where you think it does. |
| Play fails right away with an auth/503 error | `RETRO_HUB_TOKEN` was set in the *same* PowerShell that launched the server, and the client's token matches it. Without a server token, downloads return 503 by design. |
| Download fails or restarts from zero | Same token check; free disk space (games are several GB); if a file changed on the server mid-download the hash check discards it and the next Play re-downloads. |
| "Xenia executable not found" | Settings path points at the real `xenia_canary.exe`. |
| Xenia opens but the game does not start | Outside Retro Hub's control for now: check Xenia's own window/log, your GPU drivers (Xenia Canary needs Vulkan or D3D12), and whether Xenia can run that game at all (per-game compatibility varies). Try launching the same file directly with `xenia_canary.exe <path>` outside Retro Hub to separate the two. |
| Windows SmartScreen warning on the installer/exe | Expected for an unsigned test build. Verify `SHA256SUMS.txt`, then "More info → Run anyway". |

Please report back: what you clicked, the exact error text, and
the server console output. That is the test result we need.

---

# Primeira execução (build de teste para Windows)

Resumo em PT-BR do mesmo passo a passo. O texto em inglês acima
é a versão completa.

1. **Baixe** o instalador do cliente (`Retro Hub_...-setup.exe`), o
   `retro-hub-server.exe` e confira o `SHA256SUMS.txt`
   (`Get-FileHash <arquivo> -Algorithm SHA256` no PowerShell).
2. **Servidor:** numa pasta sua (ex.: `C:\retro-hub`), crie
   `library\xbox360`, defina `$env:RETRO_HUB_TOKEN =
   "um-token-longo-e-aleatorio"` **na mesma janela** do PowerShell
   e rode `.\retro-hub-server.exe`. Ele escuta em
   `http://127.0.0.1:3000` (padrão; `PORT` troca a porta,
   `RETRO_HUB_LIBRARY_DIR` troca a pasta da biblioteca, padrão
   `library`). Sem `RETRO_HUB_TOKEN`, o download fica desativado.
3. **Um jogo Xbox 360**, por exemplo
   `library\xbox360\MeuJogo.iso`, ou pasta com `default.xex`
   dentro, ou pacote GOD com `Data0000`. Reinicie o servidor após
   mexer na biblioteca (ele lê a pasta ao iniciar).
4. **Xenia Canary** instalado à mão; guarde o caminho do
   `xenia_canary.exe`.
5. **Cliente:** instale o setup, abra o Retro Hub e em
   **Settings** coloque a URL `http://127.0.0.1:3000`, o mesmo
   token do servidor, o caminho do Xenia e o limite do cache
   (padrão ~20 GiB; jogos de Xbox 360 têm vários GB). Salve e
   clique em **Refresh**.
6. **Play:** baixa o jogo para o cache com retomada, confere o
   SHA-256 e só então abre o Xenia.

Limites desta primeira versão: servidor e cliente na **mesma
PC** (o servidor só escuta em `127.0.0.1`), token trafega em
HTTP puro no localhost, e nada disso foi testado ainda numa
instalação Windows real nem com um Xenia de verdade. Se falhar,
anote o erro exato, o passo em que falhou e a saída do console
do servidor; a tabela "If something fails" acima ajuda a
diagnosticar.
