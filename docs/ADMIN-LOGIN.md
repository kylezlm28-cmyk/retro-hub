# Admin sign-in (first setup)

The web admin (`/admin`) asks for a password. Until one is set, the admin
stays locked: the only page that answers is the setup page. This is on
purpose, so the library data is never open to the network by accident.

## First time: set the password (about a minute)

1. Start the server as usual. In its window you will see a line like:

   ```text
   web admin locked: no password yet. Setup code file: <library>/.retro-hub/admin-setup-code (open /admin/setup within 15 minutes)
   ```

2. On the server PC, open that file. It contains one short code, for
   your eyes only (the file is private to the server's account). The
   code works once and stops working after 15 minutes or 5 wrong tries.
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
RETRO_HUB_ADMIN_HOSTS=192.168.1.50:8080
```

Without it, sign-in pages will refuse to load from that address. That
check is what stops other websites from reaching your admin by tricking
your browser. Localhost (`127.0.0.1`, `localhost`) always works.

## Forgotten password

On the server PC, in a terminal where the server runs:

```text
retro-hub-server set-admin-password
```

Type a new password twice when asked. It is never typed as part of the
command, nobody signed in stays signed in afterwards, and any unused
setup code stops working. Whoever can run commands on the server PC can
reset the password — treat shell access to that PC as the master key.

## Good to know

- Changing the password from the web page is not offered yet; use the
  command above. That keeps password changes off the plain home network
  until the admin gets encrypted connections or loopback-only access.
- The Windows client is not affected: it keeps using its own pairing
  code / token and never needs the admin password.
- Wrong passwords slow down more and more (up to about 10 seconds per
  try) but never lock you out for good.
