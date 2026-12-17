# Admin sign-in (first setup)

The web admin (`/admin`) has one admin account with a username and a
password. Until the account exists, the admin stays locked: the only
page that answers is the setup (registration) page. This is on purpose,
so the library data is never open to the network by accident.

## First time: create the admin account (about a minute)

1. Start the server as usual. If no admin account exists yet, its log
   prints:

   ```text
   web admin locked: no admin account yet. Open /admin/setup from an allowed admin host to choose the username and password.
   ```

   On a fresh database the admin URL `http://<server-address>:<port>/admin`
   redirects to `/admin/setup`.

2. In a browser on your home network, open the admin setup page:
   `http://<server-address>:<port>/admin/setup`
   (the same address and port you use for `http://<server-address>:<port>/admin`).

3. Choose a username and a password of at least 5 characters. The
   minimum length, plus a reminder that a longer password is stronger,
   is shown next to the password field. Submitting creates the single
   admin account and signs you in right away. From then on
   `/admin/setup` is closed and redirects to `/admin/login`.

There is no setup code file to read from the server and no server-side
step before registering. Only a request from an allowed admin host can
reach the setup page or submit the registration.

From then on, `/admin/login` asks for the username and password you
chose. You stay signed in for 8 hours on that browser, then sign in
again.

**One setting matters:** if you reach the server through the LAN proxy
address (the `192.168.x.x:<proxy-port>` address), the server must be
started with `RETRO_HUB_ADMIN_HOSTS` set to exactly that address:port,
for example:

```text
RETRO_HUB_ADMIN_HOSTS=192.168.2.4:8080
```

This setting is required on a live deploy that sits behind the LAN
proxy: without `192.168.2.4:8080` (use your proxy's exact address and
port) the sign-in and setup pages refuse to load from that address.
Localhost (`127.0.0.1`, `localhost`) always works.

## Forgotten username or password

On the server PC, run the `clear-admin-account` command as the
server's own account (`retro-hub`), or stop the server service first
and then run it. Both the database location and the full program path
are spelled out, because `sudo` drops your `DATABASE_URL` setting:
without it the command would look for a brand-new empty database and
leave your real admin account untouched.

```text
sudo -u retro-hub env DATABASE_URL='sqlite:///srv/app-data/retro-hub/data/retro-hub.db?mode=rwc' /opt/retro-hub/current/retro-hub-server clear-admin-account
```

(If your install lives elsewhere, use your service's own binary path
and its `DATABASE_URL`.) The command refuses to run when the database
file does not exist, instead of creating a new one, and tells you what
it expected to find.

It removes the admin account and signs out every session. Then open
`/admin/setup` from an allowed admin host and register a new username
and password. The old username and password stop working immediately.

Running the command as root while the service is up can leave database
sidecar files (`-wal`/`-shm`) owned by root, after which the service may
no longer be able to write its database. As the `retro-hub` account (or
with the service stopped) that cannot happen. Whoever can run commands
on the server PC can clear the account, so treat shell access to that PC
as the master key.

## Upgrading an existing database (from the setup-code version)

The account lives in a new table, `admin_account` (id = 1, username,
password hash, creation time). On startup an older database is opened
as-is: the old `admin_password` and `admin_setup` tables are left
untouched but are no longer read, and the old `admin-setup-code` file
next to the database is ignored and can be deleted.

- Because the old table held only a password hash and no username, it
  cannot become the new username + password account. If an old
  password-only row existed, `/admin/setup` opens once and the owner
  registers a username and password from an allowed admin host; the old
  hash stops being used by the new server.
- The `admin_sessions` table is unchanged, so already signed-in browsers
  stay signed in until they log out, the session expires, the owner
  registers/clears the account, or a password recovery is run.
- Rollback: the old binary still reads the untouched `admin_password`
  and `admin_setup` tables (its old setup-code flow and
  `set-admin-password` command work as before if those rows are still
  there). It does not know about `admin_account`; an account registered
  after the upgrade exists only in the new table. Prefer the new
  recovery command over rolling back just to reset the login.

## Admin over HTTPS with Tailscale Serve (recommended before any write feature)

The admin password and sign-in session travel in plain text over
the home network at the LAN address. That is tolerable for the
read-only admin today, but write powers (uploads, covers, BIOS,
devices) must not ship until the admin is reached over an
encrypted path. Tailscale Serve is already installed on this
server: it puts a proper `https://` name (valid certificate, no
browser warnings) in front of a local port, reachable only from
devices signed into Caio's tailnet.

The server supports the split this needs. With the service
started with `RETRO_HUB_ADMIN_ADDR=127.0.0.1:3012`, the admin
moves to its own loopback-only port (`3012` here): the main LAN
port then refuses every `/admin` route (plain "not found"), so a
spoofed Host arriving through the LAN TCP relay reaches nothing,
while the Windows client API on the LAN port keeps working
exactly as today. The address must be a loopback IP; the server
refuses to start on anything else. Unset, everything stays on
the one port as before.

Owner steps (a technician can do these; nothing here is run by
this change):

1. Set `RETRO_HUB_ADMIN_ADDR=127.0.0.1:3012` in the service
   environment and restart the service. Check: the LAN address
   no longer answers `/admin`, and `http://127.0.0.1:3012/admin`
   on the server PC itself redirects to sign-in (or registration
   when no account exists yet).
2. Add the tailnet name to `RETRO_HUB_ADMIN_HOSTS` (for this
   server: `homeserver.tail2d81db.ts.net`) and restart. Remove
   the LAN proxy address from that list once the HTTPS name
   works, so the plain LAN address is refused even on the
   loopback admin port.
3. Point Tailscale Serve at the admin port:
   `tailscale serve --bg --https=443 http://127.0.0.1:3012`,
   then confirm with `tailscale serve status` that the HTTPS
   name proxies to `127.0.0.1:3012`.
4. From a tailnet device, open
   `https://homeserver.tail2d81db.ts.net/admin` (no port
   needed; the bare `https://` root is not the admin page) and
   sign in. The sign-in cookie is marked `Secure` (browser sends
   it only over HTTPS). The server trusts the "arrived over
   HTTPS" note when it comes from a proxy on this machine. The
   home LAN proxy counts as "on this machine" too, so a LAN
   device could forge that note — but that only makes its own
   cookie stricter, never anyone else's looser.

**Never use `tailscale funnel`.** Funnel publishes the port to
the whole internet; Serve keeps it inside the tailnet. That is
the entire point.

Rollback: remove `RETRO_HUB_ADMIN_ADDR` (and the tailnet name
from `RETRO_HUB_ADMIN_HOSTS`) from the service environment and
restart — the admin answers on the LAN port again, as today —
and remove the Serve entry (`tailscale serve status` shows what
exists; note `tailscale serve reset` removes *all* serves on
this server, including unrelated ones, so prefer removing just
the admin handler).

One thing this does **not** encrypt: the Windows client still
talks to the LAN address in plain HTTP, pairing token included,
because the client API stays on the LAN port unchanged. Anyone
on the home network could in principle watch that token cross.
Encrypting the client is a separate future decision; keep the
home network trusted until then.

## Good to know

- Account creation and failed sign-in attempts are logged with time,
  origin and username; passwords are never logged.
- Changing the username or password from the web page is not offered
  yet; use `clear-admin-account` and register again from an allowed
  admin host. That keeps account changes off the plain home network
  until the admin gets encrypted connections or loopback-only access.
- The Windows client is not affected: it keeps using its own pairing
  code / token and never needs the admin username or password.
- Wrong usernames and wrong passwords are rejected with the same
  message, and attempts slow down more and more (up to about 10 seconds
  per try) but never lock you out for good. Registration attempts are
  rate-limited the same way.
