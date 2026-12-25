# Running a node

This page covers what an operator or publisher does on a machine: publishing, relay-only operation, transports and bridges, running a relay, publishing a seed name, IP data files, quotas and subscriptions, locked catalogs, browsing the store, the web interface, logs and monitoring. The options are in [configuration](configuration.md), and the store folder is in [storage](storage.md#store-folder).

## Publishing

| Folder | Holds | Who decides content |
| --- | --- | --- |
| Publish folder (e.g. `~/kimquy/data`) | The user's own files to share | The user: files go into a catalog they sign |
| Store folder (e.g. `~/kimquy/store`) | Shards and whole files of subscribed catalogs ([store folder](storage.md#store-folder)) | The node, within the quota the user sets |

Files enter a catalog through a publish folder, or through the publish API (`kimquy publish`, or files sent [from another computer](#publishing-from-another-computer)), which needs a license, keeps one whole copy in the store and signs a new branch version. They leave it through `kimquy unpublish`, which signs a tombstone. `kimquy import <folder>` takes the files a catalog lists from a folder or drive without the network.

### Publish folders

A publish folder is declared in the configuration file and names a catalog the node publishes:

```toml
[[folder]]
path = "~/kimquy/data"
catalog = "<catalog-id>"
into = "songs"
default_license = "CC-BY-4.0"
on_delete = "keep"
on_change = "keep"
```

- **Scan:** a running node watches its folders and scans them a few seconds after the last change. It also scans each folder at the start of every upkeep round, and after each command that reaches it, so a folder whose system reports no changes, such as a network drive, is published at the next round. A file is hashed when it is new or its size or modification time changed; a file that changes while it is hashed waits for the next round. What is wrong with one file, such as a sidecar with half a license, is reported and leaves the others alone. The store folder is never published, since it holds the node's keys. Files are hashed and encoded side by side on `compute.threads` threads ([configuration](configuration.md#compute)), and one signed version of the catalog lists up to 256 of them, so a long scan publishes as it goes.
- **Place in the catalog:** a file enters the catalog under its path in the publish folder, below the folder `into` of the catalog, or below the top folder without it. When `into` changes, the next scan gives the files their new paths; their ContentIDs and licenses stay, and other holders fetch nothing.
- **No copy:** the node links the file where it is and serves its shards from it, so a published file takes no disk in the store. The node only reads files in the folder; it never moves, changes or deletes them.
- **Licenses and settings:** `default_license`, `basis`, `jurisdictions`, `attribution`, and the `coding`, `compression`, `healing` and `bittorrent` tables of the folder (`healing.threshold`, `bittorrent.create_torrent`) apply to every file in it. [Declarations](#licenses-of-files-and-folders) and sidecars set them for single files and for folders inside. A file without a license stays pending and is not published. A change of the description, the healing threshold or the torrent setting updates the file's record at the next scan; a change of coding or compression applies to files published after it.
- **Edits:** a file whose content changes is published as a new version whose record names the old one in `replaces`. With `on_change = "keep"`, the default, the old version stays in the catalog and its holders keep it, so an edit never loses a version; with `on_change = "unpublish"`, a tombstone removes the old version, for folders whose files are updated often. Either way the node serves only the current version from the folder.
- **Moved files:** a file is known by its content, so one that is moved or renamed inside the folder, also while the node is stopped, gets its new path in the catalog and keeps its ContentID and its license. Other holders fetch nothing for it.
- **Removed files:** a published file that leaves the folder stays in the catalog with `on_delete = "keep"`, the default, and is removed by a tombstone with `on_delete = "unpublish"`; either way the node stops serving it from the folder and holds its shards like any other holder. When it comes back it is published again. A file removed with `kimquy unpublish` is not published again while its content stays the same. A file on the node's [blocklist](catalogs.md#removal-and-complaints) is skipped. A folder that is missing, or empty after files were published from it, as the mount point of a drive that is away, is reported and changes nothing. To retire every file of a folder, remove its table and unpublish them.
- **What is shared:** regular files inside the folder. Symbolic links are not followed, hidden names (starting with `.`) and the store folder are left out, and `.kimquyignore` at the root of the folder excludes files in `.gitignore` syntax. Two publish folders may not overlap.
- **Status:** `kimquy folder status` lists, per folder, the published files, the files pending a license, the files that left it, the files skipped with the reason, and the files the next scan checks. The [logs](#logs) tell when a scan publishes, when files wait for a license, leave or are skipped, and when the folder cannot be scanned; the overview of the desktop app and the web interface shows folders that cannot be scanned and files without a license.

#### Licenses of files and folders

The publisher declares what single files, or folders inside a publish folder, are published under:

```sh
kimquy folder license ~/kimquy/data/songs --license CC-BY-4.0 --attribution "Trần Thị Lan"
kimquy folder license ~/kimquy/data/map.png --license CC0-1.0 --title "Map of 1931"
```

The desktop app and the web interface do the same with the button "Licenses" beside a publish folder, which lists its files with the license of each and what gives it.

- **Where it is kept:** in the store, under `declared`, so the publish folder holds the publisher's files alone. Records in the catalog hold the license, the title, the credit and the sources of every published file; a declaration for a file that is not published yet is in the store only.
- **A file's declaration** goes with its ContentID and follows the file when it is moved, renamed, or edited where it is. A file that is moved and edited before the node sees either is a new file.
- **A folder's declaration** covers every file under it, those added later too, and goes on when the folder is renamed or moved with its publish folder, which the node tells by the published files in it. A published file that is moved out of the folder keeps the license it had. For a whole publish folder, the command changes `default_license` in its table.
- **Which one counts:** the file's sidecar, then its own declaration, then that of the nearest folder with one, then the `[[folder]]` table. `--replace` drops the declarations below the named folder, so that its license covers all but the files with a sidecar. `--clear` drops a declaration.
- **Sidecars:** a file `<file>.kimquy.toml` beside a file sets the keys of the `[[folder]]` table with `license` in place of `default_license`, plus `title` and `sources` (`scheme=identifier`). It suits folders that are copied between machines and files described by a script. The node keeps what a sidecar says as the file's declaration, so a file that is moved without it, or whose sidecar is deleted, keeps its license.

### Creating a catalog and the recovery key

`kimquy catalog create` creates a catalog of files, or with `--kind` a [directory](catalogs.md#finding-catalogs) or a [blocklist](catalogs.md#removal-and-complaints). It writes the recovery key to a new file the operator names and then moves offline ([backing up the recovery key](#backing-up-the-recovery-key)); the store folder never holds it. The owner key of each catalog the node publishes stays in the store folder, readable by its owner only. See [keys and identity](catalogs.md#keys-and-identity) for what each key does. The Catalogs page and each catalog's page in the desktop app and the web interface offer everything in this section and the four after it, and the page of a catalog this node publishes in publishes files and lists its publish folders.

- **Changing what a catalog says:** `kimquy catalog edit <catalog>` changes its name, contact address, description, home page, languages, and the coding, healing threshold and audits of files published from then on. What is not given stays. `kimquy catalog show <catalog>` prints them with the signers.
- **A new owner key**, after the old one was lost or stolen, or when people who could read it leave: `kimquy catalog recover <catalog> --recovery-key <file> --new-recovery-key-out <file>`. It works on any node that knows the catalog. The new owner key on that node takes the place of the old one, and the other signers stay. The recovery key works once, so the next one goes to a new file, to move offline.
- **A new owner on another node**, such as when the owner stops looking after the catalog: see [handing a catalog over](#handing-a-catalog-over).

A recovered catalog continues from the version the node's store holds. After a theft, run the command with the node stopped, on a store or a backup of it that has not received what the thief signed; everything the stolen key signs after that version then stops counting. On a store that has received it, the catalog keeps the thief's list of files and signers, which the publisher then corrects.

### Backing up the recovery key

Only the recovery key can give a catalog another owner key. When it is lost, nobody can replace a stolen owner key or hand the catalog over, and no command makes another one. Move its file to a USB stick or another computer as soon as the catalog exists, and keep a second copy.

`kimquy catalog check-recovery-key <catalog> --recovery-key <file>` compares a copy with the catalog, so the operator knows that it is readable and the right one. The node keeps nothing of the key, only the time of the check, and refuses a copy in the store folder, where a thief finds it beside the owner key. A key that serves several catalogs is checked for all of them at once. Until a copy was checked, the node warns in its [logs](#logs) at its start and once a day, and the overview of the desktop app and the web interface shows a reminder. Each new recovery key needs a check of its own.

In the desktop app the dialog of the system asks where new keys go. The web interface sends them to the browser as a download and takes them as an upload, so they never touch the disk of the node's machine; the dialog keeps a new key until it is closed, for another try. It does so only over HTTPS or on the loopback address, an SSH tunnel included. Over plain HTTP from another machine it asks for paths on the node's machine instead, since anyone on the way could read the key.

`kimquy catalog create --recovery-key <file>`, or "Use a key I have" in the interfaces, gives another catalog a recovery key made before. That is one file less to keep, and it ties the catalogs together: whoever gets the key can take all of them, and its KeyID, which is public, shows that they have one owner. A recovery key works once for each catalog, so replace it in every catalog it serves (`kimquy catalog recover`) before its copies are destroyed. The node refuses a key that signs for one of its catalogs, and the spent key of a catalog as the next one of the same catalog.

`kimquy catalog keys` lists the keys on this node with what each may do: `owner`, `signer`, `asking` (it waits for the owner of the catalog) or `unused` (the catalog no longer names it). For an owner key it tells when a copy of the recovery key was checked, and whether the file it was written to is still on this machine. The Keys tab of the settings page shows the same, checks copies and replaces owner keys.

### Handing a catalog over

A catalog keeps its CatalogID, its files and its other signers when it goes to another node, so its followers change nothing. To let someone publish without giving the catalog away, [add a signer](#publishing-from-several-nodes) instead.

1. The new owner's node follows the catalog, with space for its files. `kimquy catalog request-owner <catalog> --out <file> --new-recovery-key-out <file>` on it makes the next owner key, which stays there, and the next recovery key, to move offline. It writes a request to the first file and prints the KeyID of the owner key.
2. The new owner sends the request, which holds no secret, and tells the KeyID another way, such as by telephone, so nobody can put a request of their own in its place.
3. The owner runs `kimquy catalog transfer <catalog> --to <file> --key <key-id> --recovery-key <file>`, which spends the recovery key. The node of the former owner can no longer publish in the catalog, and what it published stays. A request holds for the version of the catalog that the new owner's node knew: when the catalog changed since, the new owner makes another.
4. The former owner destroys every copy of the spent recovery key. The new one changes the contact address with `kimquy catalog edit`.
5. The former owner's node follows the catalog with space until enough other nodes hold it: without that it no longer serves the files it published.

**The recovery key outranks the owner key.** Whoever has a copy of it can take the catalog. Spending it does not end that: the commands refuse a spent key, but of two resets of the same epoch nodes follow the later one, so a copy can still sign one ([specification](spec.md#reset)). Take over a catalog from someone you trust to have destroyed their copies; otherwise create a new catalog and publish its files there. When the owner cannot run the transfer, the recovery key alone also hands the catalog over: `kimquy catalog recover` on the new owner's node.

### Publishing from several nodes

Each node publishes in a shared catalog with a key of its own, so no secret is copied and one node can be stopped without the others:

1. The other node follows the catalog, and `kimquy signer key <catalog>` on it prints its KeyID. The key itself stays in its store folder.
2. The owner adds it with `kimquy signer add <catalog> <key-id> --label "Reading room"`.
3. Once the other node has synced the new header, it publishes as the owner does, with `kimquy publish` or publish folders. Any signer can remove any file.

`kimquy signer revoke <catalog> <key-id>` stops a signer and keeps what it published. With `--discard`, such as after a theft of its key, everything it published leaves the catalog, and holders delete the files no other signer lists. A revoked key cannot come back; `kimquy signer key` makes a new one. A catalog has at most 64 signers and 64 revoked ones.

### Directories and blocklists

`kimquy directory add <directory> <catalog>` lists a catalog in a directory this node publishes, with the name and description of the catalog when the node knows it, or those given with `--name` and `--description`; `kimquy directory remove` takes it off. `kimquy blocklist add <blocklist> <content-id> --reason copyright --note "..."` blocks a file for every node that follows the blocklist, and `kimquy blocklist remove` lifts the block.

### Control channel

Commands that change catalogs reach a running node through its control channel: the node listens on a loopback TCP port and writes the port and a random cookie to `control` in the store folder, readable by its owner only, and each request carries the cookie. The node applies changes one at a time, each as a new version of its branch, and runs an upkeep round after each so the change reaches the network. With no node running, a command opens the store itself.

## Relay-only operation

To keep a node's address private, set `network.address = "relay-only"`. The node goes through the relays of the public network, or through the relays that `network.relays` names; it uses the one it reaches fastest as its home relay. [Relay-fronted storage nodes](network.md#relay-fronted-storage-nodes) describes what the node does and what the relay sees, and [validation](configuration.md#validation) describes how the configuration is checked.

## Pluggable transports and bridges

The operator installs the transport program and names it in `network.transport_command`; `network.transport` selects `obfs4` or `snowflake` and `network.bridges` lists the bridges ([how transports work](network.md#pluggable-transports)).

- A node with a transport must be relay-only, and every relay in `network.relays` must have a bridge, so no connection bypasses the transport; the configuration is refused otherwise.
- A bridge line is `<transport> <ip:port> <relay URL> [key=value ...]`, for example `obfs4 192.0.2.3:443 https://relay.example.org cert=... iat-mode=0`.

To run a bridge, install the transport program on a machine whose address is not blocked and start it in front of a relay:

```sh
kimquy bridge --command /usr/bin/lyrebird --listen 0.0.0.0:443 \
  --public 192.0.2.3:443 --relay https://relay.example.org
```

It logs the bridge line, which a reader names together with the relay it leads to:

```toml
[network]
address = "relay-only"
relays = ["https://relay.example.org"]
transport = "obfs4"
transport_command = "/usr/bin/lyrebird"
bridges = ["obfs4 192.0.2.3:443 https://relay.example.org cert=... iat-mode=0"]
```

Give the line to readers directly, never in a public list: a censor who finds it blocks the address. A bridge holds no data and needs no node beside it.

Snowflake works with [a network of its own](network.md#pluggable-transports). Its bridge line names the broker, the fingerprint under which the broker lists the server, and a STUN server; the address in it is not used:

```text
snowflake 192.0.2.3:80 https://relay.example.org url=https://broker.example.org/ fingerprint=<40 hexadecimal digits> ice=stun:stun.example.org:3478
```

## Running a relay

`kimquy relay` runs a relay of the Iroh release the program uses, so it always speaks the protocol of the nodes of the same version. It serves plain HTTP; a reverse proxy with HTTPS on the same machine forwards the relay's host name, all paths included, to it:

```sh
kimquy relay --listen 127.0.0.1:3340 --url https://relay.example.org/
```

Nodes name the URL in `network.relays`. The relay binds each node's handshake to its URLs, so another relay cannot replay a handshake there; give `--url` once for each name of the relay. A relay sees the IP addresses of both ends and how much they send, never the content, and holds no data. A relay of the public network is listed in `PUBLIC_RELAYS` ([bootstrap](network.md#bootstrap-without-a-server)).

## Publishing a seed name

A node with a stable public address can help others join: its invite, which `kimquy run` logs on the terminal, goes in a TXT record of a DNS name the operator controls, one invite per record, and nodes name that DNS name in `network.seeds` ([bootstrap](network.md#bootstrap-without-a-server)). An invite longer than 255 bytes is split into several strings of the same record. Update the record when the node's address or relay changes; the invite stays valid as long as the node keeps its key, `node.key` in the store folder, so keep a copy of that file.

## IP data files

A node with IP data checks the locations that holders declare ([diversity limit](replication.md#declared-and-checked-locations)), and the map on the Network page of the desktop app and the web interface shows by country the peers it exchanges files with, its DHT contacts and the holders of its catalogs; a peer behind a relay is shown as that relay ([monitoring](#monitoring)). A node on the public network keeps DB-IP's IP to Country Lite and IP to ASN Lite (CC BY 4.0, "IP Geolocation by DB-IP") in the folder `ip-data` of its store folder: it downloads them from download.db-ip.com beside its upkeep rounds, again when a new month's files are out or a kept file cannot be read, and tries again an hour after a download that failed. A node that hides its address, with `network.address = "relay-only"` or a pluggable transport, downloads them only through `sources.http.proxy`, so its packets go to its relays alone otherwise. `ip_data.download` turns this on or off; it is off by default on a private network. An operator who names files in `ip_data.country_file` or `ip_data.network_file`, in the MaxMind DB format, has the node use those and download nothing.

With `ip_data.city`, or the switch beside the map, the map places nodes by city. The node then also downloads DB-IP's IP to City Lite, about 60 MB each month, by the same rules, and keeps 125 MB in memory; switched off, it removes the file. `ip_data.city_file` names a file to use in its place. A city is a guess from the address: it is good for data centers and institutions, and for homes and phones often names a large city or the seat of the network's operator. Only the map uses it, while placement and the diversity limit count countries and networks.

## External sources and BitTorrent

HTTP and iroh-blobs sources are on for a node with a public address, so readers and healing can fetch from the archives and providers that catalog records name ([external sources](sources.md)). The BitTorrent source is off until the operator sets `sources.bittorrent.enabled = true`, globally or per catalog: a BitTorrent swarm shows the address of every peer to every other peer, including parties that watch swarms for copyright claims, and an operator such as a library or university may not want its address listed there even for lawful content. While it reads a `btih` source, the node joins the Mainline DHT and the swarm, and it uploads pieces to other peers, during the read and [afterwards](sources.md#bittorrent) until it gave back as much as it took. Seeding is a separate choice, for the same reason: `bittorrent.seed = true`, globally or per catalog, seeds the torrents of the whole files and the [data shards](sources.md#bittorrent) the node keeps, which puts them in front of every BitTorrent client; `bittorrent.bind` sets the port peers reach, and `bittorrent.upload_rate` caps the upload.

## Serving limits

Reading is open to any peer, and a node that only reads is welcome, so a holder protects its upload with limits on what it serves rather than by refusing readers. `serve.upload_rate` caps everything the node serves on the fetch protocol, `serve.reader_rate` caps what it serves to all peers that are not audited holders together, and `serve.peer_rate` caps each such peer ([configuration](configuration.md#serve)). A holder that passed an audit of this node is served under `serve.upload_rate` alone, so self-healing keeps moving while readers wait for their share. Audit answers and DHT messages are small and not limited. Whatever the rates, the answers under way take at most 256 MiB of memory for readers and as much for audited holders, of which one peer takes 128 MiB, and a peer that reads nothing for 30 seconds is given up.

A key costs a reader almost nothing, so one that crawls with many keys gets around `serve.peer_rate`. With `serve.work_bits` set, such as 18, a holder whose readers queue for a second or more asks them for a proof of work: each proof pays for 64 MiB at the full `serve.reader_rate`, and readers without one share a quarter of that rate. The work grows as the queue does, a reader's node does it by itself when a holder is slow, and nobody works while the holder is idle. An ordinary reader pays a fraction of a second for each 64 MiB, and a crawler pays for everything it takes, whatever its number of keys ([protocol](spec.md#work-kimquywork1)).

A peer that misuses the protocols is banned for `serve.ban_time`, 10 minutes by default: the node closes its connection and refuses further ones before the handshake. Ten malformed or oversized messages within that time lead to a ban, as does going over `serve.peer_requests` in a minute when the operator sets it. A node that syncs a large catalog makes many small requests, so set that limit well above what ordinary peers reach. Audited holders are exempt from the request limit, not from the ban for malformed messages.

A ban covers the peer's key and, when it connects directly, its IPv4 address or IPv6 /64, so changing keys does not lift it. Private, loopback and carrier NAT addresses are never banned, because behind a local proxy or NAT one of them may stand for every peer; a node that sees its peers under such an address, as behind Docker's port forwarding, bans keys alone. The same holds for peers that come through a relay. Bans are kept in memory, are not shared with other nodes and do not change a holder's [standing](network.md#sybil-and-poisoning-resistance).

## Quotas and subscriptions

Each `[catalog."<catalog-id>"]` table subscribes the node to that catalog, and `storage.quota` sets the space the node gives it. `kimquy catalog follow <catalog-id> [--quota <size>]` adds the table, and in a terminal it asks for the space when `--quota` is not given; `kimquy run` reminds an operator whose node follows no catalog. `storage.pin = "full"` keeps a catalog's files whole as ordinary files under `store/files/`, for an anchor node that holds a whole collection. Without its table a catalog is followed no more: the node announces it no longer and releases its shards in the next round, while files kept whole stay under `store/files/`, since they may be the only copy. A publisher needs no quota for its own catalog: it keeps its files whole, announces the catalog, and serves it from the start. The files a node publishes do not count against the quota unless `storage.count_published` is on, so the quota stays free for the network. A catalog with `storage.quota = 0` is metadata only: searchable and readable, with nothing held. `licenses.allow` limits which licenses the node holds, and `blocklist.feeds` and `blocklist.local` name the content it refuses ([removal and complaints](catalogs.md#removal-and-complaints)).

```toml
[catalog."<catalog-id>"]
storage.quota = 0   # searchable and readable, nothing held
```

## Locked catalogs

A signature shows who published a file, not that the file is safe to open, and an owner or signer may add anything later. A followed catalog is therefore locked (`updates.lock`, on by default, globally or per catalog): the node takes the files the catalog lists when it first syncs it, and every file added since waits until the operator approves it. A file that waits is found by search and listed, and the node neither holds, imports, mounts nor reads it. Files the publisher removes go at once, approved or not, and the catalog's name, signers and owner follow its publisher as ever.

- `kimquy catalog review <catalog>` lists the files that wait, says which ones their publisher calls new versions of a file, and names the version it looked at. `kimquy run` tells when files start to wait.
- `kimquy catalog approve <catalog> --version <version>` approves them all, and refuses when the catalog changed since the review, so nothing slips in between. `--file <content-id>` approves single files. A file to refuse for good goes into `blocklist.local`.
- `kimquy catalog unlock <catalog>` takes new files without asking, and `kimquy catalog lock <catalog>` locks the catalog again at the version the node has then. The catalog's page in the desktop app and the web interface offers the same.

What was approved is compared by content, and never by the times in the records, which a publisher sets. An edited file is a new file, so its new version waits, and with `on_change = "unpublish"` the old one is gone meanwhile. A catalog this node publishes in, a directory and a blocklist feed are never locked.

New files of a catalog whose followers all lock it have no holder but their publisher until operators approve them, so a publisher keeps its node running, and a node that gives space to a publisher it trusts, such as its own institution, may unlock that catalog ([healing turns](replication.md#self-healing)).

A file that `kimquy get`, the desktop app or a pin writes carries the mark that browsers give downloads, on macOS and Windows, so the system warns before it opens a program. A mounted file carries none. Kimquy does not look for harmful content.

## Browsing the store

The store holds shards, not whole files, so it is browsed through catalogs:

- `kimquy search <query>`: searches the subscribed catalogs ([search](catalogs.md#search)).
- `kimquy get <content-id> --out <file>`: reads a file that a catalog the node keeps lists, metadata-only subscriptions included: shards from the store first, then from the catalog's holders by their `held` answers, then whole groups from the file's external sources. The file is rebuilt, checked against the ContentID and only then written under its name; an existing file is never overwritten. A running node answers it over the control channel.
- `kimquy store ls [--catalog <catalog-id>]`: per catalog, each file's path, license and size, and whether the store keeps it whole, as shards (with how many) or not at all. `kimquy catalog status` shows the live shards of each group across holders.
- `kimquy pin <catalog> [--none]`: sets `storage.pin = "full"`, or `"none"`, in the catalog's table of the configuration file, to keep its complete files as ordinary files under `store/files/`, browsable offline by any program. A pinned file replaces the shards of it that the node held: the node stores the file's bytes once and serves those shards from it ([whole files](storage.md#whole-files-on-a-node)). A running node takes the change at once ([changing a running node](configuration.md#changing-a-running-node)).
- `kimquy store reindex`: rebuilds the index from the store folder and checks every shard and whole file.
- `kimquy mount <dir>`: shows the catalogs of the running node as read-only files in an empty folder ([mounting](#mounting)).

Browsing is always read-only. Adding or changing content goes through the publish folder so every change is signed and licensed.

### Mounting

`kimquy mount <dir>` asks the running node to mount its catalogs on an empty folder, and `kimquy unmount <dir>` removes the mount; a node that stops unmounts too. Each catalog is a folder under its name, holding its files under the paths of their records. When several records share a path, as the kept versions of an edited file do, the newest has the path and the others carry the start of their ContentID in their names. The mount follows catalog changes within seconds, so a tombstoned file leaves it; a file on the node's blocklist stays listed and cannot be opened.

A file is read from its whole copy when the node keeps one. Otherwise a read takes the groups it touches from the store, the catalog's holders or the file's sources, checks every shard against the layout record, and decodes only the blocks it needs, so a program can open a long video at its end without fetching the rest. Groups read stay under `cache/` in the store folder, up to `cache.mount_size`, and the ones used longest ago go first.

| System | Mounts with | What to install |
| --- | --- | --- |
| Linux | FUSE | `fusermount3` (package `fuse3`) |
| macOS 27 and later | The NFS client of macOS, over a socket only the node's user can reach. `fuser`, the library behind it, marks this way of mounting as experimental. | Nothing |
| macOS before 27 | [macFUSE](https://macfuse.github.io) | macFUSE, and a build of `kimquy` with the `macfuse` feature ([development](development.md)) |
| Windows | Not supported | `kimquy get` reads single files |

A node that is told to stop, with Ctrl-C or by a service manager, removes its mounts first. After one that was killed, macOS 27 removes the mount as the process ends, while on Linux the folder fails with "Transport endpoint is not connected" until `fusermount3 -u <dir>`, and with macFUSE the mount stays until `umount <dir>`.

## Web interface

The [desktop app](installation.md#desktop-app) and the web interface show the same pages: what needs attention, search, the catalogs with their health and space, publishing in your own, the [files of the node's machine](#files-of-the-nodes-machine), the transfers under way, the network and every option. The header of a table sorts it up, down or not at all, and chooses its columns, which each browser or app remembers. The files of a catalog are shown in their folders, each asked of the node as it is opened, or as one list. The settings page begins with the name of the node ([names](network.md#names)), and the theme and language of the pages, which each browser or app remembers: light or dark, one of 41 languages, or as the system has them. The tabs after it hold the [keys](#backing-up-the-recovery-key) and the options, by what they are for: storage, network, sharing, external sources, web and guests, and upkeep. Each option has what it does and its default, taken from the comments of [`config/kimquy.toml`](../config/kimquy.toml), and each tab shows them in sections that fold, with the ones that few people change in a section of their own. The page also edits the whole configuration file as text. Either way the node checks what is typed as the configuration loader does, while it is typed, and saves only what it accepts. What is not saved outlives a reload of the page, and the page asks before it is left. The pages follow the node: it tells the desktop app and the browser each time it did something, over `/api/events` in a browser, so a change shows within a second. A proxy in front has to pass that stream on as it comes; without it, a page asks again every 15 seconds. `kimquy run` serves the web interface where `web.listen` says:

```toml
[web]
listen = "127.0.0.1:8433"
```

The node logs `Open the web interface at http://127.0.0.1:8433/#<token>` on the terminal at its start. Open that address once: the page trades the access token for a session cookie, and the browser needs only `http://127.0.0.1:8433/` after that. The token is in the file `web-token` in the store folder, readable by its owner only, and gives full control of the node. Delete the file and restart the node to end every session. A service manager or Docker keeps what a program writes on the terminal, such as `journalctl -u kimquy` or `docker logs kimquy`.

The node serves plain HTTP, so keep it on the loopback address and reach it from another machine in one of these ways:

- **SSH tunnel:** `ssh -L 8433:127.0.0.1:8433 <machine>`, then open the logged address on your own machine.
- **Proxy with HTTPS:** a web server on the node's machine that forwards a host name of its own to `web.listen`, all paths included. The [terminal](#terminal) needs a proxy that forwards WebSockets and passes on the header `Host` as the browser sent it.

The node menu at the top of the sidebar switches to another node by the address the node logged, token included. The desktop app keeps each address and token in `nodes.json` in its configuration folder, readable by its owner only, and makes the calls itself, so the page never holds a token. A browser keeps the addresses for the page's own address and opens the other node's own web interface.

In a container, listen on `0.0.0.0:8433` and publish the port on the loopback address of the machine with `-p 127.0.0.1:8433:8433`.

A browser names files and folders by their path on the node's machine, sends its own files ([below](#publishing-from-another-computer)), and downloads what it reads and what is in the folders of the [Files page](#files-of-the-nodes-machine). An option changed on a page goes to the configuration file, and the node takes it as [changing a running node](configuration.md#changing-a-running-node) describes. The same calls serve other programs: `POST /api/call` takes `{"method": ..., "params": ...}` with the header `Authorization: Bearer <token>`, `GET /api/files/<content-id>` downloads a file of a catalog, `GET /api/folder-files?root=<folder>&path=<path>` one of a folder on the node's machine, `PUT /api/uploads/<id>/<bytes there>` adds a piece to a file that `openUpload` began, and `GET /api/terminal` is the WebSocket of a [terminal](#terminal). The methods are the variants of `Call` in `crates/kimquy-api/src/call.rs`.

A browser also shows files on the page, there and on the [page for guests](#page-for-guests): images, sound, video, PDF, plain text and EPUB books, up to 256 MiB. The media type comes from a list in `app/src/utils/viewer.ts` and never from the file, and types that can run scripts, such as HTML and SVG, are only downloaded. A book is shown without its scripts, links and styles, in a frame that runs nothing and calls no server. The desktop app opens files with the person's own programs.

### Terminal

The web interface can open a shell of the node's machine, for work that the pages do not cover. It is off until the configuration file on that machine turns it on:

```toml
[web]
terminal = true
```

The node reads the option each time a terminal opens, so no restart is needed, and turning it off ends the open ones within half a minute. The web interface refuses to change this option, whether as a setting or in the text of the file; edit the file on the machine, or use the settings of a desktop app that runs there.

- **What it gives:** a login shell of the account that runs the node, as strong as SSH to that account. Whoever has it reads and changes every file of the account, the catalog keys in the store folder among them, and runs any program. Turn it on only where the web interface is reached through an SSH tunnel or a proxy with HTTPS, and run the node under an account of its own.
- **Who gets it:** a browser that is signed in, on the node's own pages, whose person types the access token again. A session left open is not enough, and guests never reach it. A desktop app that shows a remote node opens that node's terminal in the browser.
- **What the access token gives without it:** far-reaching control all the same. It changes every other option, some of which name programs that the node runs (`sources.<plugin>.command`, `network.transport_command`), and it adds folders of the machine whose files it then publishes, reads, changes and deletes. Keep the token as safe as a password of the account, with the terminal on or off.
- **The shell:** the one in `$SHELL`, else the one of the account, or `bash` or `sh` where that lets nobody in, as for the account of a service; PowerShell on Windows. It starts in the home folder, and the `kimquy` commands in it find the node.
- **How it ends:** closing the page ends the shell and every program it started, also those in the background; `tmux` and other programs that begin a session of their own go on. A browser that does not answer for 90 seconds counts as closed, and stopping `kimquy run` ends all of them. At most 8 are open at once.
- **Logs:** the [logs](#logs) tell when a terminal opened, ended or was refused for a wrong token, never what was typed or shown.
- **In a container:** the shell sees the container alone, with its read-only system and few programs. Run the container with an init process (`init: true` in Compose, `--init` with Docker), which clears away what a shell leaves behind, as the [Compose example](../deploy/README.md#docker-compose) does.
- **As a systemd service:** the limits of the unit hold for the shell too. With the installed one it writes to `/var/lib/kimquy` alone, `sudo` does not work, and programs of the shell count toward the limits of the service.

### Publishing from another computer

"Publish a file" in the desktop app and the web interface takes files and whole folders of the computer in front of the person, chosen or dropped. Files dropped anywhere on a page open it with the catalog the page shows, or with a choice of the node's own catalogs. The web interface, and a desktop app that shows a remote node, also publish a file by its path on the node's machine. The button "Add files" beside a publish folder sends them into that folder.

- **Into a catalog:** the node keeps each file in the store and publishes it under its path in the chosen folder, below the folder of the catalog that the person names. All files of one go get the same license. A file that changes on the computer later is not published again; a publish folder on the node's machine is for files that change.
- **Into a publish folder:** the node puts the files into the folder and publishes them as any other in it, under a license given with them or the folder's own. It never replaces a file that is there, and the folder must be writable for the node's account.
- **Files that are there already:** the page asks the node first and does not send a file whose path the destination has with the same size, so choosing a folder again sends only what is missing. A file that was edited to the same size counts as the same. A different file at the path stays, and the page names it; in a catalog the person can put the new one in its place, which signs a tombstone for the old one, and "Send files again that are there already" does so for all of them from the start. The node compares the content of what arrives: a file that the catalog or the publish folder has at another path stays there and is not listed twice.
- **In pieces:** a file goes in pieces of 8 MiB, each a request of its own, so the size limits of proxies and of services such as Cloudflare do not stop large files. When a proxy refuses a piece as too large, or the connection breaks, the pieces get smaller, down to 256 KiB. The node publishes in the background, so no request waits long.
- **Broken connections:** sending goes on by itself where it stopped. After the page was closed, choosing the same files again goes on with those that are half there. The node removes what the person cancels at once, and what nobody goes on sending after a week.
- **Space:** the node refuses a file for which its drive has too little space, keeping 256 MiB free.

Hidden files, whose names start with `.`, are left out. Only a browser with the access token can send files; the [page for guests](#page-for-guests) takes none.

### Files of the node's machine

The Files page shows the files in the publish folders, and in the folders that `files.folders` names:

```toml
[files]
folders = ["/srv/scans"]
```

There a person makes folders, renames, moves and deletes files and folders, saves files to their own computer, and sends files from it as [above](#publishing-from-another-computer). Files sent into a folder that is no publish folder get no license and are not published until they are in one.

- **What it reaches:** nothing outside these folders. Hidden names and symbolic links are left out, and so are the store folder, which stays read-only, and the configuration file. A folder that holds one of these two, or that the page shows as a folder of its own, cannot be moved, renamed or deleted. The page can do what the node's account can.
- **Nothing is replaced:** a file or folder stays where it is when something has its name at the new place. Each file of a selection has its own result, so one that fails leaves the others alone.
- **Licenses go along:** a file or folder keeps the license it is published under ([licenses of files and folders](#licenses-of-files-and-folders)), in another publish folder and its catalog too, and a sidecar goes with its file. Where the new place gives the same license, nothing is declared.
- **The catalogs follow:** the node scans a publish folder soon after a change. A file that moved inside it has its new path in the catalog; one that left it or was deleted stays in the catalog or leaves it as `on_delete` says.
- **Between drives:** the node copies first and deletes the original once the copy is whole, in the background.
- **Deleting is for good:** there is no trash. Where the node serves a published file from the folder and no other node holds it, deleting it loses the file, and the page says how many of the files are published.

### Page for guests

A node can show catalogs to people who have no access token, such as the readers of a library. The page has an address of its own, so the web interface that controls the node stays where it is:

```toml
[guest]
listen = "127.0.0.1:8434"
total_rate = "5 MiB"

[catalog."<catalog-id>"]
guest.show = true
guest.downloads = "whole"
```

`kimquy run` logs the address of the page at its start. The page is plain HTTP for anyone who reaches it, so put a proxy with HTTPS in front of it that forwards a host name of its own to `guest.listen`. A desktop app serves no page for guests.

- **What guests see:** each catalog of files with `guest.show`, which its page in the web interface also switches: its description, contact address for complaints, home page, folders and files with license and credit, a search in them, how many files have enough live pieces, and its ID, by which others follow it. The page has `network.name` as its title.
- **What guests see of the node:** nothing by default. `guest.show_node` tells its ID, version, the space it uses and how many nodes it knows, `guest.show_map` shows the countries of those nodes by number, and `guest.show_invite` gives its invite, with which others join the network through it.
- **What guests download:** `guest.downloads` is `none` to look only, `whole` for the files the node keeps whole, or `all` for the others too. For those the node asks other holders as a guest downloads, which takes its bandwidth twice, and keeps what it read in the cache of [mounts](#mounting). It does so only under the licenses `licenses.allow` accepts.
- **Limits:** `guest.total_rate` holds for all downloads together, `guest.download_rate` for each, and `guest.downloads_at_once` for their number. They apply to a running node, also to downloads under way. A download that broke off goes on where it stopped, and one whose guest takes nothing for a minute ends.
- **What guests never reach:** the calls of a guest are a list of their own, `GuestCall` in `crates/kimquy-api/src/guest.rs`. None changes anything, and no answer names a catalog that is not shown, an address or key of another node, a path on the machine or a transfer. Files that wait for approval, were removed or are on the blocklist are not listed.

The health of a catalog is asked of its holders at most every 15 minutes, however many guests look. A page that is open shows a changed catalog within some seconds: the node tells up to 500 pages, over `/api/events`, when guests see something else, at most every 5 seconds and never of its other work. Pages beyond that number look by themselves every minute.

#### Feeds for other programs

The page for guests also serves its catalogs in two forms that other programs read. They tell what guests see and offer the files guests may download, under the same limits.

| Address | Form | For |
| --- | --- | --- |
| `/opds` | [OPDS 1.2](https://specs.opds.io/opds-1.2): the catalogs, then the files of each, the latest first, with a search | Reading apps, which add it as a catalog |
| `/oai` | [OAI-PMH 2.0](https://www.openarchives.org/OAI/openarchivesprotocol.html) with Dublin Core (`oai_dc`): each catalog is a set, each file a record | Library systems and search services, which harvest the metadata |

A record in OAI-PMH is named `oai:kimquy.org:<catalog-id>/<content-id>`, and its date is when its entry was published. The repository keeps no record of removed files (`deletedRecord` is `no`), so a harvester that wants them gone harvests again from the beginning. The addresses in the answers take the host name of the request, and `https` when the proxy sets `X-Forwarded-Proto: https`.

## Logs

A running node writes events to the terminal (the standard output stream) and to a file for each day, `kimquy.<date>.log` with the date in UTC, in the folder `logs` of the store folder. The options of [`log`](configuration.md#log) set the level, the folder and how many files stay. The desktop app writes the same files.

- **Problems** are warnings: a catalog that fails to sync, a used-up quota, a publish folder that cannot be scanned, a catalog short of holders, files that wait for approval, a holder that fails audits or sends wrong bytes, a banned peer, and a recovery key without a [checked copy](#backing-up-the-recovery-key). A problem that lasts is told once, and its end too.
- **The start** tells the working directory, the configuration file, the version, the store folder, the settings that decide how others reach the node, how many seeds answered, the node's ID and the addresses it serves.
- **Work** is information: the stop of the node and the signal that asked for it, shards fetched and rebuilt, files published and released, and each change that a command or an interface signs, with the catalog and the reason when it is refused.
- **On the terminal alone:** the invite and the address of the web interface with its access token, at every `log.level`, since log files are passed on to others. With `--log-format json` the invite is the field `invite`.
- **What stays out:** keys, searches, and which file somebody reads. The log names catalogs, folders and the peers it warns about, so its folder is readable by the node's account only.

`kimquy run --log-level` (`RUST_LOG`) takes a filter that stands above `log.level`, such as `kimquy=debug,iroh=info` to follow the network library too, and `--log-format json` (`KIMQUY_LOG_FORMAT`) writes a JSON object on each line. `kimquy relay` and `kimquy bridge` take both and write to the terminal.

## Monitoring

- `kimquy catalog status <catalog>` shows the holders of a catalog, where each is counted, how long each has passed this node's audits, and the files below their durability target ([durability target](replication.md#durability-target)).
- The Transfers page of the desktop app and the web interface shows each file the node reads, takes to hold, rebuilds, serves or seeds, with its rate, progress and peers. A peer is shown by its IP address and country, or by the relay it is reached through, which hides both. A file that others fetch has no progress, since only they know how much of it they have. The node keeps this in memory alone and forgets a transfer 20 seconds after its last byte, because it says who reads what. The map on the Network page draws the same traffic as lines between this node and the countries of its peers. A dot stands in the right country and not at the place of a node, or with `ip_data.city` near the city the IP data guesses ([IP data files](#ip-data-files)), and one mark with a number stands for a place with more than seven nodes. A relay that files move through has a mark of its own, where the IP data places the relay; the peers behind it are counted there, and their countries stay unknown.
- The Invites tab of the Network page lists the invites and seed names the node joins through, asks each of their nodes whether it is there, and removes the ones from `network.seeds`. The Contacts tab lists every node it knows, also those behind a relay.
- `kimquy catalog needs` lists the catalogs the node follows, and those the directories it follows list, that have fewer holders than shards per group, most in need first, with how many established holders: those that pass this node's audits and have passed them, or those of a node in `reputation.trusted`, for a week. An operator with space to give picks from it and follows a catalog with `kimquy catalog follow`.
- A node checks each catalog it publishes once a day, a large one over several rounds, and the [logs](#logs) warn when the catalog has fewer holders than shards per group, or files below their durability target, with how many only an external source can rebuild.
- A node asks GitHub once a day whether a newer release is out (`releases.check`), and the Overview page and the logs tell of it. The request shows GitHub the node's IP address and version. A node that hides its address asks only through `sources.http.proxy`.
- `kimquy folder status` shows the state of each publish folder ([publish folders](#publish-folders)), and `kimquy folder license` declares the license of files and folders in one ([licenses](#licenses-of-files-and-folders)).
- `kimquy config show` prints the value in effect for each option and the scope that set it.

### Alerts

A node tells its operator when a catalog it publishes is short of holders or has files below their durability target, and when a newer release is out:

- **Notifications:** the desktop app shows them through the system, also while its window is closed. It tells of the same catalog at most once a week.
- **Webhook:** the node posts each message as JSON to the address in `alerts.webhook`, also when a catalog has enough holders again. A message that the address does not take waits, up to 50 of them, and is sent again in the next upkeep round.

```json
{
  "event": "catalogWeak",
  "text": "Kimquy: the catalog \"Maps\" has 12 of the 40 holders it needs, 3 files below their target and 0 that only an external source can rebuild.",
  "content": "...",
  "details": { "catalog": "<catalog-id>", "name": "Maps", "holders": 12, "needed": 40, "belowTarget": 3, "needsSource": 0 }
}
```

`event` is `catalogWeak`, `catalogRecovered` or `newRelease`. Slack, Mattermost and Google Chat show `text`, and Discord shows `content`, which holds the same words. The address may be on the node's own machine or network, so only the configuration file and the desktop app change it.
