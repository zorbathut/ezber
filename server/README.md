# shuhari-server

The sync server for Shuhari: for each user, a mailbox that numbers the records their devices send as they arrive and gives them back in that order, and the links from their files to blobs; for all users together, the blobs. Everything it keeps was sealed on a device under the account's key: it never sees a password, an event, a file or a file's name. It checks only shapes and, for a blob, that its bytes hash to its id. Each user's data is their own; a blob is shared by the users who send the same bytes (the same media file, sealed under a key made from its content).

It speaks plain HTTP. Put an HTTPS proxy in front of it, as for any small web service. A device takes a plain `http://` address, but warns at every sync that its traffic travels in the clear (except to its own machine): the data is sealed, but the secret it signs in with is not.

## Running it

The server is supported on Unix only (Linux, say): elsewhere it runs, for tests, but does not make its data directory and files private, and says so when it starts.

```sh
shuhari-server serve --data-dir /srv/shuhari
```

`--data-dir` must be an absolute path; the directory is created if it is missing, and made its owner's alone (mode 700, tightened if it was open to others). Run the server under a service manager (a systemd unit, say) as a user of its own that owns the data directory. One server serves a data directory at a time; a second refuses to start. A data directory written before devices encrypted what they send (format 1) is refused rather than loaded: nothing of the old kind was deployed, and its passwords and plaintext events cannot be carried over; move it away and add the users again. A device's `sync.json` of that time (which held the password) is likewise refused, with a message to set sync up again.

It listens on `127.0.0.1:8470`, this machine only, for the proxy to reach. `--listen ADDRESS:PORT` chooses another address; one beyond this machine is served unencrypted, and the server says so when it starts.

## Users

```sh
shuhari-server user add --data-dir /srv/shuhari owner
```

A name is 1 to 32 lowercase letters, digits, `-` and `_`. `user add` prints a **setup code** (26 letters and digits in groups of four) on its first line: give it to the user. Their first device sets the account up with it and with the password they choose there; the code is used up then. No command takes or shows a password, and the server never receives one: a device stretches the password itself (argon2id, with the user name and a random salt the account's first device drew, which the server gives anyone before signing in) and signs in with a secret derived from it (`auth`). The server keeps only hashes of the setup code and of `auth`, and the salt.

On the devices:

```sh
shuhari-cli sync-setup --data-dir D --server https://sync.example.org --user owner --password-file owner.password --setup-code-file owner.code   # the first device
shuhari-cli sync-setup --data-dir D --server https://sync.example.org --user owner --password-file owner.password                               # every other
shuhari-cli sync --data-dir D
```

All of one person's devices use the same user. `shuhari-cli sync-password --data-dir D --new-password-file new.password` changes the password; every other device is refused until it is set up again with the new one.

`user list` lists the users, each `new` (waiting for its first device) or `ready`. `user remove` removes a user and deletes their data. **`user reset`** deletes a user's data and prints a new setup code: every device is refused until the first device sets the account up again (with a new key, so a device that still holds the old one is told to join again rather than sending what no one could read); the devices hold every event and file, and send them all again. Use it for a forgotten password, or after losing a device, since a device holds the account's key.

**Guessing.** The setup code is random (128 bits). `auth` is not: it holds no more than the password's own strength, made slow to guess by the stretching. So:

- anyone who can reach the server and knows a user name can guess **online**: fetch the account's salt, stretch each guess (argon2id, 64 MiB and three passes, at their own cost) and try the `auth` it gives. The server does not limit sign-ins; a rate limit in the proxy in front helps;
- anyone who sees an `auth` (a proxy's log of the `Authorization` header, plain `http://`) or holds a copy of the server's data (its hash of `auth`, and the account's key wrapped under the password) can guess **offline**, at the stretching's pace on their own machines.

The password's strength is what holds against both. A device takes one of at least 12 characters; use a long passphrase, or a random one such as `openssl rand -base64 18` gives. The salt is drawn anew for each account (and each password change), so a dictionary made ahead of time for a common user name is no use, and the same name and password on two servers give two different `auth`s.

## What the server and its operator can see and do

The data is unreadable without the account's key. What the server, and whoever runs it or holds its data, can still see or do:

- **See**: user names, and when a user's password changes (a new `auth` and salt); for each user, how many records there are, each record's size in steps of 256 bytes, the order they arrived in, and when the user's devices were active (when requests come, from which address, with each client's User-Agent; roughly how many devices, by their pattern); how many links the user holds (one per distinct file), their ids, stable for as long as the account, and when one is replaced; every blob's exact size (the file's own size and 16 bytes, so a known media file is recognised by its size), the day it was created and the day it was last used. A link is put right after its blob, and a round asks about the blobs its user's links name, so which blobs belong to whom can be inferred from the timing as well as from the days. Each event id travels in clear (a random UUID, telling nothing of its content).
- **Media are encrypted convergently**: the same file gives the same blob for every user, so that two users' copies of a picture are stored once. The cost: anyone who holds a media file's exact bytes (a picture from a shared deck, say) can compute its blob id and learn that *some* user of this server has it.
- **Do**: delete, withhold, reorder or roll back records and blobs. A device detects a record or blob it cannot read (it is skipped and counted, `N records could not be read`) but **does not detect omissions**, and the order in which devices saw events is not protected against a malicious operator. A record skipped is passed over for good under the mailbox id of that start; it is offered again only after the server next starts (a new mailbox id).
- **Any authenticated user can fill the disk**: blobs are shared and not attributed to users. The server prints each user's total uploaded bytes per day on its error output, by name only.
- **Guess passwords offline**, as Guessing above says.

## Devices lost, passwords forgotten, resets

- **A stolen device** gives whoever holds it everything it held, and its `auth` and the account's key: they can sign in, read everything on the server, and write to it.
- **Changing the password** (`sync-password`, or Home) cuts off server access with the old `auth` at once; every other device then says "enter your password again". It keeps the account's key: someone holding the old key material (a stolen device) *and* a copy of the server's data can still read later records. `auth` alone is enough to change the password, so a thief can lock the owner out the same way.
- **A reset** (`user reset`) is the remedy for both: the first device to give the new code sets the account up with a **new** salt and key, so old sign-in values (an old device's `sync.json`) stop working even if the same password is chosen again; every other device signs in again, and each sends everything it holds again. After losing a device, still choose a new password: the device holds `auth`, from which the old password can be guessed offline.
- **A lost answer** to changing the password: the device tries the new password once before saying it was not changed.
- **A forgotten password** also means a reset: nothing on the server can be read without it, and the devices re-upload what they hold.
- **Data from before the rename from Ezber** (a server run as `ezber-server`) was sealed under the encryption's old labels, which no device reads now, and an old server refuses the new builds' blob uploads. Replacing it is a step of the switch in the repository's `CLAUDE.md` ("Switching from Ezber"): deploy this server, then reset the user once, at the point the checklist says.

## HTTPS in front

HTTPS at the proxy still matters: the data is sealed, but `auth` (which signs in, and can change the password) and the metadata above are not. The "not encrypted" warning a device gives for plain `http://` stays for that reason.

Any proxy that terminates HTTPS and passes requests to `127.0.0.1:8470` will do. It must let through:

- request bodies up to 256 MiB (the largest snapshot, sealed; media files are up to 128 MiB, event batches up to 32 MiB). A proxy's default limit is far smaller (nginx: 1 MB), and then the first sync fails: `shuhari-cli sync` reports files refused by "the server or a proxy in front of it" and, for a large batch of events, "the server or a proxy in front of it refused the request as too large (HTTP 413)";
- a request taking up to 30 minutes to send or receive its body (a large file over a slow phone connection), and up to 2 minutes for the server's first byte of answer (it hashes a blob before it answers);
- keep-alive: the server closes a connection idle for 30 seconds. A proxy that keeps connections to it open must close them sooner, or it may reuse one the server is closing and answer 502.

nginx, with a certificate obtained elsewhere (certbot, say); checked with nginx on loopback:

```
server {
	listen 443 ssl;
	server_name sync.example.org;
	ssl_certificate     /etc/letsencrypt/live/sync.example.org/fullchain.pem;
	ssl_certificate_key /etc/letsencrypt/live/sync.example.org/privkey.pem;
	client_max_body_size 300m;
	client_body_timeout 35m;
	proxy_read_timeout 35m;
	proxy_send_timeout 35m;
	proxy_request_buffering off;
	location / {
		proxy_pass http://127.0.0.1:8470;
	}
}
```

nginx speaks HTTP/1.0 to the server and keeps no connection open unless an `upstream` block with `keepalive` says so; then set `keepalive_timeout 25s` there.

Caddy obtains and renews a certificate by itself, provided the name resolves to the machine and ports 80 and 443 reach it. **Unverified**: this was not run.

```
sync.example.org {
	request_body {
		max_size 300MB
	}
	reverse_proxy 127.0.0.1:8470 {
		transport http {
			read_timeout 35m
			write_timeout 35m
			keepalive 25s
		}
	}
}
```

**Logging.** `shuhari-server` logs no request: it prints where it listens, a warning if that is beyond this machine, how many blobs it deleted at a start if any, internal errors (never credentials or anything a device sent), and once a day, shortly after UTC midnight, the bytes each user uploaded the day before (lost if the server stops before then) (`shuhari-server: uploads on 2026-11-18: owner sent 1234 bytes`). A proxy's access log must not record the `Authorization` header (it carries `auth`, or the setup code, merely base64-encoded: either lets its holder read and write the account's mailbox, though not open what is in it) or bodies. Caddy writes no access log without a `log` directive, and is documented to redact `Authorization` in it unless `log_credentials` is set (unverified). nginx's default access log format records no headers or bodies but does record the user name of Basic sign-ins (`$remote_user`). Check yours.

## Limits and memory

A user holds at most 100,000 links (one per file; a put beyond that is refused, saying why), so that their listing, which every round reads, stays within what a device takes as an answer (64 MiB). The server refuses larger bodies with HTTP 413, and a body that does not arrive in 30 minutes with 408. It serves at most 128 connections at once, closes one whose request head has not arrived (or that has waited for its next request) for 30 seconds, and ends any connection after an hour. Blobs are held whole in memory while they are received, checked or sent, on the server and on the device. Allow the server some hundreds of megabytes beyond its own use, more if several devices upload large files at once.

## What to back up

The whole data directory: `server.db` (the users, the hashes of their secrets, each account's salt and wrapped key, and the secret of the stand-in salts), `users/<name>/<generation>/mailbox.db` with its `-wal` and `-shm` files (each user's records and links) and `blobs/` (every user's sealed files). `tmp/` holds only blobs being received; `lock` is the running server's. Back up with the server stopped and no `user` command running: a copy of `server.db` and the mailboxes taken at different moments may name a generation the copy lacks, whose account then fails on every device until restored properly. If it must run, use SQLite's own backup (`sqlite3 FILE ".backup COPY"`) of each `mailbox.db` first and of `server.db` last, with no `user reset` meanwhile; never copy a database while it is written. A copy holds only ciphertext, but whoever holds it can try passwords against the wrapped keys (see Guessing).

The devices hold every event too; the files are on the server and on the device that imported them.

**Blobs unused for long are deleted when the server starts.** A blob's modification time is the day it was last stored, asked after or fetched (a UTC midnight, so it tells days only). At each start, before it listens, the server deletes the blobs last used more than 365 days before the newest use of any blob (or before today, should a blob be dated in the future), counted from that newest use rather than from today, so that a start after a long outage, or on a restored copy, does not delete everything. Every device sends at each sync every file its events need, so a blob in use stays; one deleted that a device still needs is sent again at its next sync. Nothing is deleted while the server runs. At a start the server also removes, saying so, what a `user remove` or `user reset` left behind if it stopped short. It refuses to start on a data directory whose `server.db` is missing beside users' data, rather than making a new one that names no user.

## Restarts and restores

Each user's mailbox id is drawn anew each time the server starts, and when the account is reset. A device keeps its place in the mailbox by that id, so at its first sync after a start it sends every event it holds and takes in every event the server holds, passing over what it already has: one whole exchange per start (about 2.5 s a device at 20,000 events, measured on loopback with a debug build, `measure_the_exchange_after_a_start_at_20000_events`). **[measured]**

That makes a restore safe. To restore: **stop the server, restore the data directory, start it.** Events the copy lacks come back from whichever device still holds them, its own or those it received from others. Never replace a database or the directory under a running server: a device that has seen more than the replaced data holds stops with an error saying the server should be restarted, but one that has seen less would not notice. Moving or copying the data directory to another machine is a restore too: stop, copy, start.
