# First run (Windows test build)

For the first hands-on test: one Windows PC running both the
server and the client, one Xbox 360 game. Xenia Canary is
fetched automatically by the client (step 3). Running the client
on a second PC on your home network is also possible behind a
proxy; see "Server address and home LAN" in step 1. In the real
setup the server does not run on Windows: it runs on the
homeserver (Linux), usually as a service, and only the client
runs on this PC. Running both on this one PC is just this test
build's shortcut.

**Requirements on the Windows PC:** Windows 10 or newer, and the
Microsoft Visual C++ 2015-2022 Redistributable (x64). Both
Windows binaries (the client and this test build's server exe)
need `VCRUNTIME140.dll`, and the installer does not bundle the
redistributable. On a clean Windows install a missing-DLL dialog
can appear instead of the app starting; install the
redistributable from Microsoft and try again.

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
.\retro-hub-server.exe
```

No pairing credential to invent or type. On first start the
server generates its own random pairing credential, stores it
next to the exe (never printed; see the environment table below
for the file setting). On Unix the file is owner-only (0600),
including an existing loose file, which the server tightens on
load; on Windows there is no 0600, so the file inherits the
folder's ACLs (access-control list) instead. The server prints a
**pairing code** like `Pairing code: 4821-7730`. In the client
you enter that code once (step 4); the client exchanges it during
pairing, stores the result itself, and never shows it. The code
is single-use, expires after 10 minutes, and wrong guesses lock
pairing for a few minutes; restart the server to print a new one.

Where you see the pairing code depends on how the server runs:

- **Console window:** the `Pairing code: ...` line appears in
  the window, next to the `listening on ...` line.
- **As a service:** there is no console window. Look for the same
  `Pairing code: ...` line in the service log, that is, wherever
  the service runner sends the server's standard output (the
  service journal on Linux, or a redirected log file, for
  example, on Windows). Restart the service to mint a fresh code.

Environment variables the server reads:

| Variable | Default | Meaning |
|---|---|---|
| `RETRO_HUB_TOKEN` | *(unset)* | Optional override: use this exact value instead of the generated one. Pairing is then disabled and you enter this value in the client's **Manual sign-in** setting instead (step 4). |
| `RETRO_HUB_TOKEN_FILE` | `retro-hub-token.txt` | Where the generated token is stored (only used when `RETRO_HUB_TOKEN` is unset). |
| `RETRO_HUB_LIBRARY_DIR` | `library` | Folder scanned at startup (relative to where you run the exe). |
| `PORT` | `3000` | Port on `http://127.0.0.1:3000`. |
| `DATABASE_URL` | `sqlite://retro-hub.db?mode=rwc` | SQLite database file, created on first run next to where you run the exe. Delete it to force a full rescan/hash. |
| `RETRO_HUB_METADATA_FILE` | `library\.retro-hub\metadata.json` | Optional per-game display metadata (genre, year, developer, description, cover/art image paths) keyed by library-relative path. Missing file = games show without that info. |
| `RETRO_HUB_METADATA_ONLINE` | *(unset)* | Set `1` to also fill missing genre/year/developer/description from Wikidata (CC0 facts, no account; results cached on disk next to the metadata file). Off by default; downloads never depend on it. |

Cover/art images from the sidecar must sit next to the metadata
file (paths in it are relative to that folder). They are served
to the client only through the paired channel and shown from an
in-memory `data:` URL, never as a server URL. Note: with
`RETRO_HUB_METADATA_ONLINE=1`, the server sends each game title
that still needs facts to wikidata.org to look them up (results
are then cached on disk; the lookup runs in the background and
never blocks the game list or downloads).

You should see a `Pairing code: ...` line, a `library scan of
library: ...` line, and `retro-hub-server listening on
http://127.0.0.1:3000`. Quick check in another PowerShell:
`Invoke-RestMethod http://127.0.0.1:3000/health` should answer
`status: ok`.

### Web admin (optional)

The read-only admin UI is at `http://127.0.0.1:3000/admin`. On the
first access it opens `/admin/setup` and asks you to create the single
admin account: choose a username and a password of at least 5
characters (the rule and the longer-is-stronger hint are shown next to
the password field). There is no setup code to read from the server;
submitting creates the account,
signs you in, and closes `/admin/setup`. Later visits use
`/admin/login` with the same username and password. A host outside the
allowed admin hosts list (`RETRO_HUB_ADMIN_HOSTS`) cannot open the
admin or register.

If you forget the username or password, run the server binary with the
`clear-admin-account` command against the existing database, for
example on the test build:

```powershell
.\retro-hub-server.exe clear-admin-account
```

It clears the admin account and all sessions (it refuses to create a
new database), then you can register again from an allowed host at
`/admin/setup`. See [ADMIN-LOGIN.md](ADMIN-LOGIN.md) for the full
guide, the LAN proxy address setting and labels.

### Server address and home LAN

The server listens only on loopback (127.0.0.1, not
configurable; that address means "this same PC"), so the
simplest setup is the client on the same PC with the default
Server URL `http://127.0.0.1:3000`.

To use the client from another PC on your home network, put a
reverse proxy (a small forwarding program such as Caddy or
nginx) in front of the server on the server PC. The proxy
listens on the LAN and forwards every request unchanged to the
server on loopback, for example:

```text
client PC --HTTP on home LAN--> proxy on server PC --> http://127.0.0.1:3000
```

```nginx
server {
    listen <proxy-port>;
    location / {
        proxy_pass http://127.0.0.1:3000;
    }
}
```

`<proxy-port>` and `<server-pc>` below are placeholders you must
substitute before using them: replace `<proxy-port>` with a free
port number on the server PC (nginx will not accept the angle
brackets as written), and `<server-pc>` with your server PC's
name or LAN address.

Then enter the proxy address as the client's **Server URL**
(step 4), for example `http://<server-pc>:<proxy-port>` (with
both placeholders substituted as above). The
client accepts a LAN address in that setting; it only checks
that the value looks like an `http://` or `https://` URL.

This path is plain HTTP, trusted home LAN only, and it is
unsupported and unhardened: the pairing exchange and downloads
travel unencrypted, and the proxy adds no login of its own. Never
expose this server, directly or through a proxy, to the
internet. If you do not want a proxy, run the client on the same
PC as the server.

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

## 3. Xenia Canary: automatic

You no longer install Xenia by hand. On the first **Play** (or
when you press **Download Xenia Canary now** in Settings), the
client downloads a pinned Xenia Canary build (release `02d2cb5`
of the official `xenia-canary/xenia-canary-releases` repository,
over HTTPS only), verifies its SHA-256
(`1adbb2c1c69cbd5fabadb43d03b4c407db3b245de922e11aba699867c68d0796`)
before unpacking, unpacks it safely into the app-data
`emulators\xenia-02d2cb5` folder, and fills the **Xenia
executable** setting in automatically. Progress is shown in the
status line; a checksum mismatch refuses to unpack. Typing a
path into **Xenia executable** in Settings still overrides the
automatic copy (leave it blank to go back to automatic). Runs
are launched from Xenia's own folder (for its beside-the-exe
assets), but the config Retro Hub hands it is the client's own
profile: every launch passes `--config` pointing at a
client-written profile in the client's `profiles` folder, plus
`--fullscreen=true`. A `xenia.config.toml` beside the exe is
therefore bypassed, and the client's profile is rewritten on
every launch, so hand edits to it do not stick.

## 4. Install and configure the client

1. Run the `Retro Hub ...-setup.exe` installer.
2. Open Retro Hub. On first launch the app shows the first-access
   pairing screen (**Connect to your server**):
   - **Server address:** `http://127.0.0.1:3000` (default, same PC),
     or the proxy address from step 1 when the client runs on
     another PC on the home LAN.
   - **Pairing code:** the code from the server console or
     service log (step 1). Enter the **Server address**, enter the
     **Pairing code**, and press **Pair and open library**: the client
     stores the pairing result for you and never shows it, then
     opens the library right away. (Only if the server answers
     that pairing is disabled, because its owner set the override
     from the environment table, choose **Advanced sign-in** on the
     pairing card instead: the pairing code field turns into
     **Manual sign-in value**, where you type the value the server
     owner gave you. The value is then stored plain-text in the
     client's local config file, sent only as an
     `Authorization: Bearer` header, and never shown back.)
   - Once paired, Settings > Server shows the paired server and no
     longer asks for a pairing code. To change server or pair again,
     open Settings > Server > Advanced and confirm **Re-pair this
     PC** (opens the pairing screen with the current server
     prefilled for a new code; the old pairing stays until the new
     code succeeds) or **Disconnect this PC** (clears the pairing
     and returns to the first-access screen).
   - **Xenia executable:** leave blank for the automatic download
     (step 3), or type a full path to override it in Settings.
   - **Cache limit (MiB):** default `20480` (~20 GiB); `0` means
     unlimited. Downloaded games live in the app cache folder
     (shown under Settings); oldest games are evicted past the
     limit. Xbox 360 games are several GB each.
3. After pairing the library loads by itself. If the server cannot be
   reached or the pairing is rejected, the screen names the cause and
   offers **Retry** and **Open Settings**; in Settings, changes go
   through **Save settings**.

**Updates:** the client checks for a newer build at startup. If
one is available, a small icon appears in the top bar — there is
no full-screen popup. Click that icon to open Settings > About,
where you check for updates, download the new build and verify
its checksum yourself. Retro Hub never installs an update by
itself; you run the downloaded installer.

## 5. Play

Play is wired up for three systems. Xbox 360 games launch
through Xenia Canary (step 3). SNES and GBA games launch through
RetroArch, but only when RetroArch is already installed on this
PC: the client looks in its managed emulators folder and then in
the standard per-machine install locations, and downloads
nothing. The matching core must also be installed next to
RetroArch (`snes9x_libretro.dll` for SNES, `mgba_libretro.dll`
for GBA, in its `cores` folder). For any other system Play fails
right away with "no emulator is configured for system ... yet"
(see "If something fails").

Click **Play** on an Xbox 360, SNES or GBA game. The client
fetches the manifest, resolves the system's emulator, downloads
each file into the cache with resume (an interrupted download
continues where it stopped), verifies the SHA-256 of everything
downloaded, and only then launches the emulator with the game
path (`default.xex` for folder games, the `.iso` for disc images).
Progress is shown while downloading. A file whose hash does not
match is thrown away with the game's cache folder, so the next
Play downloads it clean.

## If something fails

| Symptom | Check |
|---|---|
| Client: "Could not load the library" | Server running? `http://127.0.0.1:3000/health` answering on the server PC? Server URL in Settings matches how you run it: `http://127.0.0.1:3000` on the same PC, or the proxy address from step 1 on the home LAN? |
| Game list empty | Server console or service log's `library scan` line; library layout in step 2; you restarted the server after adding files; `RETRO_HUB_LIBRARY_DIR` points where you think it does. |
| Server exits at startup: "cannot tighten token file … to owner-only (0600)" | The token file must be owned by the user that runs the server, so the server can set it to 0600 (step 1). If it was pre-provisioned by root, `chown` it to the server user or run `chmod 600 <token-file>` once as root, then start the server again. On a read-only mount, point `RETRO_HUB_TOKEN_FILE` at a writable place instead. |
| Pairing rejected (401) or locked (429) | The code is single-use and expires after 10 minutes: restart the server to print a fresh one. Five wrong codes lock pairing for a few minutes (429). A 503 means pairing is disabled on the server; enter the sign-in value the server owner gave you under **Advanced sign-in** > **Manual sign-in** in Settings instead (step 4). |
| Play fails right away with an auth/503 error | Pair again with a new code from the server console or service log (see above). A 503 means pairing is disabled on the server; use the sign-in value the server owner gave you under **Advanced sign-in** > **Manual sign-in**. |
| Download fails or restarts from zero | Same pairing check; free disk space (games are several GB); if a file changed on the server mid-download the hash check discards it and the next Play re-downloads. |
| Problem message above the game list | The client names the problem it found: pairing not done, server unreachable, 401, 503 (pairing disabled on the server), or an empty library. Follow that text first. Exactly how an empty library is shown may vary; if no games appear, check the layout in step 2. |
| "Xenia download failed" / checksum mismatch | Check internet access (the download is ~5 MB from GitHub). A checksum mismatch means the file changed in transit; nothing was unpacked. Press Play or the Settings button to retry. If you typed a manual Xenia path, check that file exists. |
| Xenia opens but the game does not start | Outside Retro Hub's control for now: check Xenia's own window/log, your GPU drivers (Xenia Canary needs Vulkan or D3D12), and whether Xenia can run that game at all (per-game compatibility varies). Try launching the same file directly with `xenia_canary.exe <path>` outside Retro Hub to separate the two. |
| Play on SNES/GBA: "RetroArch is not installed on this PC, so this system cannot be played yet" | Install RetroArch on this PC first. Retro Hub does not download it: the client looks in its managed emulators folder and then in the standard per-machine install locations, and fails before downloading the game when it finds none. |
| Play on SNES/GBA: "RetroArch core snes9x_libretro.dll is not installed next to RetroArch (...); install the core to play this system" (GBA names `mgba_libretro.dll`) | Install that core next to RetroArch, in its `cores` folder, then press Play again. |
| Play: "no emulator is configured for system ... yet" | That system has no emulator wired up in this build. Play supports Xbox 360 (Xenia) and SNES/GBA (RetroArch, when installed); other systems can appear in the list but cannot be played yet. |
| App does not start; a dialog says a DLL such as `VCRUNTIME140.dll` is missing | Install the Microsoft Visual C++ 2015-2022 Redistributable (x64) — Windows 10 or newer is also required (see "Requirements" at the top). The installer does not bundle the redistributable. |
| Windows SmartScreen warning on the installer/exe | Expected for an unsigned test build. Verify `SHA256SUMS.txt`, then "More info → Run anyway". |

Please report back: what you clicked, the exact error text, and
the server console or service log output. That is the test
result we need.

---

# Primeira execução (build de teste para Windows)

Resumo em PT-BR do mesmo passo a passo. O texto em inglês acima
é a versão completa.

1. **Baixe** o instalador do cliente (`Retro Hub_...-setup.exe`), o
   `retro-hub-server.exe` e confira o `SHA256SUMS.txt`
   (`Get-FileHash <arquivo> -Algorithm SHA256` no PowerShell).
2. **Servidor:** numa pasta sua (ex.: `C:\retro-hub`), crie
   `library\xbox360` e rode `.\retro-hub-server.exe`. Nada de
   credencial para inventar ou digitar: na primeira execução o
   servidor gera a credencial de pareamento sozinho, guarda sem
   imprimir (arquivo configurável na tabela de variáveis do texto
   em inglês) e mostra um **código de pareamento**, ex.
   `Pairing code: 4821-7730`, na janela do console ou, rodando
   como serviço, na linha correspondente do log do serviço.
   O código vale uma vez, por 10 minutos; reinicie o servidor
   para gerar outro. (Opcional: se o servidor responder que o
   pareamento está desligado (503), você digita em **Manual sign-in**,
   dentro da seção recolhida **Advanced sign-in**, o valor que o
   dono do servidor passou; ver a tabela de variáveis do texto em
   inglês.) Ele escuta
   só em loopback
   (127.0.0.1, não configurável),
   `http://127.0.0.1:3000` (padrão; `PORT` troca a porta,
   `RETRO_HUB_LIBRARY_DIR` troca a pasta da biblioteca, padrão
   `library`).
3. **Um jogo Xbox 360**, por exemplo
   `library\xbox360\MeuJogo.iso`, ou pasta com `default.xex`
   dentro, ou pacote GOD com `Data0000`. Reinicie o servidor após
   mexer na biblioteca (ele lê a pasta ao iniciar).
4. **Xenia Canary: automático.** Não precisa instalar à mão: no
   primeiro **Play** (ou pelo botão **Download Xenia Canary now**
   em Settings), o cliente baixa a versão fixada `02d2cb5` do
   repositório oficial `xenia-canary/xenia-canary-releases`
   (HTTPS), confere o SHA-256 antes de descompactar, instala em
   `emulators\xenia-02d2cb5` nos dados do app e preenche o caminho
   nas configurações sozinho. Um caminho digitado em **Xenia
   executable** continua valendo como manual.
5. **Cliente:** instale o setup e abra o Retro Hub. No primeiro
   acesso o app mostra a tela de pareamento (**Conecte-se ao seu
   servidor** / **Connect to your server**): informe **Endereço do
   servidor** `http://127.0.0.1:3000` (mesma PC; para outra PC na
   LAN doméstica, o endereço do proxy do passo 1 em inglês), o
   **Código de pareamento** do console ou do log do servidor, e
   clique em **Parear e abrir a biblioteca**: a credencial de
   pareamento é salva sozinha e nunca é mostrada, e a biblioteca
   abre em seguida. Só se o servidor responder que o pareamento
   está desligado (503) é que você usa **Acesso avançado** no
   próprio cartão de pareamento: o campo do código vira **Valor de
   acesso manual**, onde você digita o valor que o dono do servidor
   passou. Depois de pareado, a aba Server de Settings mostra o
   servidor pareado e não pede mais código; para trocar de servidor
   ou parear de novo, use **Avançado** nessa aba e confirme **Parear
   este PC de novo** (abre a tela de pareamento com o servidor já
   preenchido para um código novo; o pareamento antigo continua até
   o novo funcionar) ou **Desconectar este PC** (apaga o pareamento
   e volta à tela de primeiro acesso). Ajuste o limite do cache em
   Settings (padrão ~20 GiB; jogos de Xbox 360 têm vários GB). Se
   algo estiver errado (sem pareamento, servidor desligado, código
   recusado 401, pareamento bloqueado 429, biblioteca vazia), a tela
   de erro diz a causa e oferece **Retry** e **Open Settings**; siga
   esse texto primeiro.
6. **Play:** Xbox 360 roda pelo Xenia Canary. SNES e GBA rodam
   pelo RetroArch, mas só se ele já estiver instalado nesta PC
   (o cliente não baixa o RetroArch nem os cores
   `snes9x_libretro.dll`/`mgba_libretro.dll`): sem RetroArch ou
   sem o core, o Play falha com a mensagem que explica o que
   falta. Para qualquer outro sistema, o Play falha com
   "no emulator is configured for system ... yet". Em todos os
   casos: baixa o jogo para o cache com retomada, confere o
   SHA-256 e só então abre o emulador.
7. **Metadados (opcional):** um arquivo `metadata.json` ao lado da
   biblioteca (`library\.retro-hub\metadata.json`, ou a variável
   `RETRO_HUB_METADATA_FILE`) pode trazer gênero, ano, desenvolvedor,
   descrição e capas por jogo; sem o arquivo, o jogo aparece só com
   o nome. Com `RETRO_HUB_METADATA_ONLINE=1` o servidor também
   completa gênero/ano/desenvolvedor/descrição pelo Wikidata
   (fatos CC0, sem conta, com cache em disco); desligado por padrão
   e nunca necessário para baixar ou jogar. Com essa opção ligada,
   o título de cada jogo que ainda precisa de informações é
   enviado ao wikidata.org; a busca roda em segundo plano e nada
   trava por causa dela.
8. **Admin web (opcional):** em `http://127.0.0.1:3000/admin`, no
   primeiro acesso, crie a única conta de administrador com um
   usuário e uma senha de pelo menos 5 caracteres (a regra e a dica
   de que uma senha mais longa é mais forte aparecem ao lado do campo
   de senha). Não há código de configuração para
   ler no servidor: ao enviar, a conta é criada, você entra e
   `/admin/setup` fecha. Depois use `/admin/login` com o mesmo
   usuário e senha. Se esquecer usuário ou senha, rode
   `.\retro-hub-server.exe clear-admin-account` (limpa a conta e as
   sessões no banco existente, sem criar um novo) e registre de novo
   em `/admin/setup`. Só hosts da lista `RETRO_HUB_ADMIN_HOSTS`
   alcançam o admin; veja `docs/ADMIN-LOGIN.md`.

Limites desta primeira versão: o servidor escuta só em loopback
(127.0.0.1, não configurável), então cliente e servidor na
**mesma PC**; para
outra PC na LAN doméstica, um proxy na frente do servidor (sem
suporte e sem proteção, HTTP puro, só LAN confiável, nunca
internet). O Play abre Xbox 360 (Xenia) e SNES/GBA (RetroArch,
se instalado). Se a biblioteca
estiver vazia, siga a mensagem do cliente e confira o layout do
passo 3. Nada disso foi testado ainda numa instalação Windows
real nem com um Xenia de verdade. Se falhar, anote o erro exato,
o passo em que falhou e a saída do console ou do log do
servidor; a tabela "If something fails" acima ajuda a
diagnosticar.
