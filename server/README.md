# ezber-server

The sync server for one person's devices: a mailbox that numbers events as they arrive and gives them back in that order, and a store of the files the events name (Anki snapshots, media manifests, media), each checked against its name before it is kept. It relays and keeps what the devices send; it does not interpret the events. One data directory is one user.

It speaks plain HTTP on this machine (`127.0.0.1:8470` unless `--listen` says otherwise). Put a reverse proxy with a publicly trusted certificate in front of it: the devices refuse a server URL that is not `https://`, except one on their own machine.

## Running it

```sh
ezber-server serve --data-dir /srv/ezber
```

`--data-dir` must be an absolute path; the directory is created if it is missing. Run it under a service manager (a systemd unit, say) as a user of its own that owns the data directory.

### Behind Caddy

Caddy obtains and renews a Let's Encrypt certificate for the name by itself, provided the name resolves to the machine and ports 80 and 443 reach it. A `Caddyfile`:

```
sync.example.org {
	reverse_proxy 127.0.0.1:8470
	# Caddy sets no body limit of its own; this one caps requests just above the server's largest (see the limits below).
	request_body {
		max_size 300MB
	}
	# No `log` directive: Caddy writes no access log without one.
}
```

**Logging.** Neither the server nor the proxy should log `Authorization` headers or request bodies: the header is a device's token, the bodies are the review history and the collection. `ezber-server` logs neither (it prints where it listens and internal errors only). Caddy's access log, if you turn it on with `log`, records request headers but redacts `Authorization` and cookies unless the global option `log_credentials` is set; leave that unset, and never add body logging. Other proxies differ: check that yours does not record the header.

### Limits

The server refuses larger bodies with HTTP 413:

| What | Largest |
| --- | --- |
| a batch of events (`POST /v1/events`) | 32 MiB (devices send far less at once) |
| a snapshot (compressed, as stored) | 256 MiB |
| a media manifest | 32 MiB |
| a media file | 128 MiB (above Anki's own 100 MiB limit for syncing a media file) |

A proxy with limits of its own must let these through. A media file larger than the limit stays on the device that imported it; `ezber-cli sync` says so. Files are held whole in memory while they are received or sent.

## Tokens: one per device

```sh
ezber-server token add --data-dir /srv/ezber desktop
ezber-server token add --data-dir /srv/ezber phone
```

Each prints a new token once (26 characters of base32 in groups, 128 random bits). The server keeps only its SHA-256. Put the token in a file on the device and set the device up:

```sh
ezber-cli sync-setup --data-dir D --server https://sync.example.org --token-file desktop.token
ezber-cli sync --data-dir D
```

`token revoke --data-dir /srv/ezber phone` refuses that token from its next request on, while the server runs; `token list` shows the labels. A lost phone: revoke its token.

## What to back up

The whole data directory: `server.db` (the events and the token hashes) and `files/`. `tmp/` holds only files being received; leftovers are removed at start. Back `server.db` up with SQLite's own backup (`sqlite3 /srv/ezber/server.db ".backup /backup/server.db"`) or with the server stopped, not by copying the file while it is written.

The devices hold every event too, so the server's copy is one of several; but the files are only on the server and the device that imported them.

## Restarts and restores

The mailbox's id is drawn anew each time the server starts. A device keeps its place in the mailbox by that id, so at its first sync after a start it sends every event it holds and takes in every event the server holds, passing over what it already has: one whole exchange per start (about 1.4 s a device at 20,000 events, measured on loopback). **[measured]**

That makes a restore safe. To restore: **stop the server, restore the data directory, start it.** Events the copy lacks come back from whichever device still holds them, its own events or those it received from others. Never replace `server.db` or the directory under a running server: a device that has seen more than the replaced data holds stops with an error saying the server should be restarted, but one that has seen less would not notice. Moving or copying the data directory to another machine is a restore too: stop, copy, start.
