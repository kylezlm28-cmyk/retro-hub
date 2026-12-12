# Admin sign-in (first setup)

The web admin (`/admin`) asks for a password. Until one is set, the admin
stays locked: the only page that answers is the setup page. This is on
purpose, so the library data is never open to the network by accident.

## First time: set the password (about a minute)

1. Start the server as usual. In its window you will see a line like:

   ```text
   web admin locked: no password yet. Setup code file: /var/lib/retro-hub/admin-setup-code (open /admin/setup within 15 minutes)
   ```

   The exact path is printed there; it lives next to the server's
   database, in a folder the server's own account can write. (The
   games library folder may be read-only to that account, so the
   code is never kept there.)

2. On the server PC, read that file. In a terminal:

   ```text
   sudo -u retro-hub cat /var/lib/retro-hub/admin-setup-code
   ```

   Use the path your server printed instead of the example above.
   It contains one short code, for your eyes only (the file is
   private to the server's account, owner-only). The code works
   once and stops working after 15 minutes or 5 wrong tries.
   If it expires, just restart the server: a fresh code is written.

3. In a browser on your home network, open the admin setup page:
   `http://<server-address>:<port>/admin/setup`
   (the same address and port you use for `http://<server-address>:<port>/admin`).

4. Type the setup code and choose a password of at least 12 characters.
   Sign-in happens right away.

From then on, `/admin` asks for that password. You stay signed in for
8 hours on that browser, then sign in again.

**One setting matters:** if you reach the server through the LAN proxy
address (the `192.168.x.x:<proxy-port>` address), the server must be
started with `RETRO_HUB_ADMIN_HOSTS` set to exactly that address:port,
for example:

```text
RETRO_HUB_ADMIN_HOSTS=192.168.2.4:8080
```

This setting is required on a live deploy that sits behind the LAN
proxy: without `192.168.2.4:8080` (use your proxy's exact address and
port) the sign-in pages refuse to load from that address.

Without it, sign-in pages will refuse to load from that address. That
check is what stops other websites from reaching your admin by tricking
your browser. Localhost (`127.0.0.1`, `localhost`) always works.

## Forgotten password

On the server PC, run the command as the server's own account
(`retro-hub`), or stop the server service first and then run it.
Both the database location and the full program path are spelled
out, because `sudo` drops your `DATABASE_URL` setting: without it
the command would quietly create a brand-new empty database and
your real password would stay unchanged.

```text
sudo -u retro-hub env DATABASE_URL='sqlite:///srv/app-data/retro-hub/data/retro-hub.db?mode=rwc' /opt/retro-hub/current/retro-hub-server set-admin-password
```

(If your install lives elsewhere, use your service's own binary
path and its `DATABASE_URL`.) The command refuses to run when the
database file does not exist, instead of creating a new one, and
tells you what it expected to find.

Running it as root while the service is up can leave database
sidecar files (`-wal`/`-shm`) owned by root, after which the service
may no longer be able to write its database. As the `retro-hub`
account (or with the service stopped) that cannot happen.

Type a new password twice when asked. It is never typed as part of the
command (no password in the command line), nobody signed in stays
signed in afterwards, and any unused setup code stops working.
Whoever can run commands on the server PC can reset the password —
treat shell access to that PC as the master key.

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
   on the server PC itself redirects to sign-in.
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

- Changing the password from the web page is not offered yet; use the
  command above. That keeps password changes off the plain home network
  until the admin gets encrypted connections or loopback-only access.
- The Windows client is not affected: it keeps using its own pairing
  code / token and never needs the admin password.
- Wrong passwords slow down more and more (up to about 10 seconds per
  try) but never lock you out for good.
