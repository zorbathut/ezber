# ezber-server

The sync server for Ezber: for each user, a mailbox that numbers the events their devices send as they arrive and gives them back in that order, and a store of the files the events name (Anki snapshots, media manifests, media), each checked against its name before it is kept. It relays and keeps what the devices send; it does not interpret the events. Devices sign in with a user name and password (HTTP Basic); each user's data is their own.

It speaks plain HTTP. Put an HTTPS proxy in front of it, as for any small web service. A device takes a plain `http://` address, but warns at every sync that the password and the data travel in the clear (except to its own machine).

## Running it

```sh
ezber-server serve --data-dir /srv/ezber
```

`--data-dir` must be an absolute path; the directory is created if it is missing, and made its owner's alone (mode 700, tightened if it was open to others). Run the server under a service manager (a systemd unit, say) as a user of its own that owns the data directory. One server serves a data directory at a time; a second refuses to start.

It listens on `127.0.0.1:8470`, this machine only, for the proxy to reach. `--listen ADDRESS:PORT` chooses another address; one beyond this machine is served unencrypted, and the server says so when it starts.

## Users

```sh
ezber-server user add --data-dir /srv/ezber owner --password-file owner.password
```

A name is 1 to 32 lowercase letters, digits, `-` and `_`. The password comes from `--password-file` (one line; the line break at its end is not part of it) or, without it, from standard input, where at a terminal it is asked for (and shows as it is typed); never from the command line, where it would stay in the shell's history. It must be at least 12 characters. `user password` changes it, `user list` lists the users, and `user remove` removes one: their data stays in `users/<name>/`, comes back if the name is added again, and is deleted by deleting that directory with the server stopped.

**The password is the only secret.** Anyone who can reach the server and knows the user name can try passwords, at about 160 a second at most (the server hashes two at a time, for everyone together **[measured]**). Use a long random one, such as `openssl rand -base64 18` gives: at that pace it would take far longer than the universe has existed. A proxy in front can add rate limiting of its own. Many refused sign-ins for one name are reported on the server's output (`10 refused sign-ins for user 'owner' in the last minute`), by name only.

On a device:

```sh
ezber-cli sync-setup --data-dir D --server https://sync.example.org --user owner --password-file owner.password
ezber-cli sync --data-dir D
```

All of one person's devices use the same user. **After losing a device**, give the user a new password (`user password`) and set the other devices up again with it: the old password is refused from the next request on.

**Passwords** are kept only as argon2id hashes (19 MiB, 2 passes, 1 lane). A device's credentials are hashed once per server start, not on every request; a device signed in waits on no one else's sign-in. Every refusal reads alike, whether the user is unknown or the password wrong.

## HTTPS in front

Any proxy that terminates HTTPS and passes requests to `127.0.0.1:8470` will do. It must let through:

- request bodies up to 256 MiB (the largest snapshot; media files are up to 128 MiB, event batches up to 32 MiB). A proxy's default limit is far smaller (nginx: 1 MB), and then the first sync fails: `ezber-cli sync` reports files refused by "the server or a proxy in front of it" and, for a large batch of events, "the server or a proxy in front of it refused the request as too large (HTTP 413)";
- a request taking up to 30 minutes to send or receive its body (a large file over a slow phone connection), and up to 2 minutes for the server's first byte of answer (it checks a snapshot before it answers);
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

**Logging.** `ezber-server` logs no request: it prints where it listens, a warning if that is beyond this machine, and internal errors, never credentials, payloads or file contents. A proxy's access log must not record the `Authorization` header (it carries the password, merely base64-encoded) or bodies. Caddy writes no access log without a `log` directive, and is documented to redact `Authorization` in it unless `log_credentials` is set (unverified). nginx's default access log format records no headers or bodies but does record the user name of Basic sign-ins (`$remote_user`), not the password. Check yours.

## Limits and memory

The server refuses larger bodies with HTTP 413, and a body that does not arrive in 30 minutes with 408. It serves at most 128 connections at once, closes one whose request head has not arrived (or that has waited for its next request) for 30 seconds, and ends any connection after an hour. Files are held whole in memory while they are received, checked or sent, on the server and on the device. Hashing passwords takes at most about 40 MiB (two at a time), however many sign-ins arrive. Allow the server some hundreds of megabytes beyond its own use, more if several devices upload large files at once.

## What to back up

The whole data directory: `server.db` (the users and their password hashes) and `users/` (each user's `mailbox.db` and files). `tmp/` holds only files being received; `lock` is the running server's. Back up with the server stopped, or `server.db` and each `mailbox.db` with SQLite's own backup (`sqlite3 FILE ".backup COPY"`), not by copying a database while it is written.

The devices hold every event too; the files are on the server and on the device that imported them.

## Restarts and restores

Each user's mailbox id is drawn anew each time the server starts. A device keeps its place in the mailbox by that id, so at its first sync after a start it sends every event it holds and takes in every event the server holds, passing over what it already has: one whole exchange per start (about 1.4 s a device at 20,000 events, measured on loopback). **[measured]**

That makes a restore safe. To restore: **stop the server, restore the data directory, start it.** Events the copy lacks come back from whichever device still holds them, its own or those it received from others. Never replace a database or the directory under a running server: a device that has seen more than the replaced data holds stops with an error saying the server should be restarted, but one that has seen less would not notice. Moving or copying the data directory to another machine is a restore too: stop, copy, start.
