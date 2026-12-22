# Catalogs

A catalog is a list of content signed by one publisher. Anyone can rebuild a search index from catalogs, so losing a search gateway does not lose the ability to search. The catalog formats are in the [specification](spec.md#3-catalogs).

## Catalog structure

A catalog has a header signed by its owner key, and one branch per signer key, each holding a records tree and a tombstones tree. Every part is CBOR in the deterministic encoding of RFC 8949, so the same content always gives the same bytes and hashes, and a node refuses bytes in any other encoding. Records, tombstones and headers may carry extra keys starting with `x-`; a node keeps keys it does not know and ignores them, so fields are added without a format change. Maps that decide who controls a catalog or what a node may replicate (genesis, signers, resets, branch roots, licenses, publisher parameters, tree nodes) take no extension keys, because a key one node ignores could mean something to another. Each field has a size limit fixed by the format version, and a record or tombstone is at most 64 KiB, so a catalog cannot carry oversized junk. The test vectors are in `tests/vectors/catalog-v2.json`.

### Keys and identity

Each catalog has its own keys, unlinkable to node keys. A key is a hybrid of ML-DSA-65 and Ed25519 (Composite ML-DSA, RFC 10073), and a signature needs both parts, so it holds as long as either algorithm does, also against a quantum computer. Keys are named by a KeyID, the BLAKE3 hash of the public key; the key itself, about 2 KiB, stands beside the signatures it checks.

- **Owner key:** signs the header, which names the signers. It is used rarely and can be kept offline.
- **Genesis:** the KeyIDs of the first owner key and the first recovery key. `CatalogID = BLAKE3(genesis)`; subscriptions, holder records, configuration and `kimquy` commands name catalogs by CatalogID, so the ID stays the same when keys change. Because the recovery KeyID is part of the ID, a stolen owner key cannot name another recovery key.
- **Signer keys:** each machine that publishes into the catalog has one, and signs its own branch. A catalog run from one machine uses the owner key as its only signer.
- **Recovery key:** kept offline; only its KeyID is published, first in the genesis, then in each reset. It replaces a lost or stolen owner key, and only a reset can change it.

Signers never coordinate: each branch has its own version numbers, so two machines can publish at the same moment without conflicting versions.

### Header

Signed by the owner key with the domain prefix `kimquy-catalog-header-v2`:

| Field | Content |
| --- | --- |
| `format`, `catalog`, `owner`, `seq`, `time` | Format version, CatalogID, owner public key, header version number (increasing) and time |
| `kind` | What the records tree holds: `content` (file records, the default), `directory` (other catalogs, [finding catalogs](#finding-catalogs)) or `blocklist` (blocked ContentIDs, [removal and complaints](#removal-and-complaints)) |
| `name`, `description`, `homepage` | Shown to people who browse or subscribe; `name` is required |
| `contact` | Address for copyright complaints; required |
| `languages` | Main languages of the content, as BCP 47 tags |
| `signers` | KeyIDs of the signers allowed to publish branches, at most 64, each with a label (such as the machine or team) |
| `revoked` | Former signers, at most 64, each with the last branch `seq` whose content stays valid |
| `defaults` | Publisher parameters for every file that does not override them, under their configuration names: `coding.data`, `coding.parity`, `coding.block_size`, `healing.threshold`, `placement.max_share_per_country`, `placement.max_share_per_network`, `audits.per_holder_per_day`, `compression.codec`, `compression.level`, `compression.min_saving`, `bittorrent.create_torrent` |
| `successor` | Set in the last header signed by an owner key that is being retired: the next owner key, with a signature by that key over the CatalogID and `seq` |
| `signature` | Signature by the owner key over all fields above |

### Branch root

One per signer version, signed by the signer key with the domain prefix `kimquy-catalog-branch-v2`:

| Field | Content |
| --- | --- |
| `format`, `catalog`, `signer`, `seq`, `time` | Format version, CatalogID, signer public key, branch version number (increasing) and time |
| `records` | Root hash of the branch's records tree |
| `tombstones` | Root hash of the branch's tombstones tree |
| `signature` | Signature by the signer key over all fields above |

### Catalog head

The DHT keeps, per CatalogID, the genesis, the handoff headers, the resets, the latest header and the latest branch root of each signer, like IPNS. A node takes the header with the highest `seq` whose owner chain verifies (see [key rotation and recovery](#key-rotation-and-recovery)), and for each signer the header allows the branch root with the highest `seq` that verifies. Ties between two different versions with the same `seq` go to the encoding with the higher hash, so every node picks the same one. These travel together as a **catalog head** (at most 1 MiB). Merging two heads keeps only what counts: the resets and handoffs that apply, the current header and each signer's current branch root, so heads from many peers merge in any order to the same bytes.

### Merged view

Subscribers see one catalog: the union of the records of all valid branches. When two branches hold a record with the same ContentID, the one with the later `time` wins, with the signer key as the tie-breaker, so every node picks the same record. A tombstone in any branch removes its ContentID from the merged view, because removal must not depend on which machine published the file, unless the winning record is newer than every tombstone for it: that record restores a file removed by mistake. Newer means a later `time`, and a tombstone wins a tie. Within one branch the publishing tool gives each change a time after the last change to the same ContentID, and a branch refuses a change that is not newer; across branches signers keep their clocks synchronized.

### Record

One per file, keyed by ContentID:

| Field | Content |
| --- | --- |
| `content_id` | BLAKE3 of the original file |
| `layout_id` | Hash of the [layout record](storage.md#layout-record), which holds the codec, the coding parameters and every shard hash |
| `size` | Length of the original file in bytes |
| `media_type` | MIME type |
| `path` | Relative path and file name, used by `kimquy mount` and `store ls` |
| `title`, `authors`, `date`, `language`, `description` | Metadata for search; `title` is required |
| `identifiers` | Open map of standard identifiers, such as `doi`, `isbn` and `arxiv` |
| `sources` | [External source](sources.md#identifiers) entries `(scheme, identifier)` |
| `license` | Required; see below |
| `replication` | Overrides of the header's replication parameters (`healing.threshold`, `placement`, `audits.per_holder_per_day`) for this file |
| `replaces` | ContentID of the earlier version of this file, when the file changed |
| `added` | When the file was first published |
| `time` | When this version of the record was published; the merged view compares records and tombstones by it |

The `license` field has an `id` that is an SPDX license expression (such as `CC-BY-4.0` or `CC0-1.0`), `public-domain`, `LicenseRef-own-work` or `unknown`. `public-domain` also requires `basis` (why, such as "author died 1940") and `jurisdictions` (ISO 3166 country codes where the claim holds, or `*` for everywhere), because public domain differs between countries. An optional `attribution` holds the credit text that licenses such as CC BY require.

### Tombstone

One per removed entry, filed under the entry's key: `key` (the ContentID, or the CatalogID in a directory), `reason` (`copyright`, `legal`, `error`, `superseded` or `other`), an optional `note` and `time`. Removing a file deletes its record from the signer's branch and adds a tombstone in the same branch version. Restoring a file adds its record again in a later version. Tombstones stay in the tree, so a node that syncs late still sees the removal and, after a restore, the order of the two. Nodes that deleted the shards of a restored file take them again through placement, and self-healing rebuilds any group that fell too low.

### Where publisher parameters live

Parameters that change the stored bytes (coding and compression) are in the layout record, so every holder reads them with the shards. Replication parameters are defaults in the header with overrides in the record. A publish folder or a `.kimquy.toml` sidecar is a convenience on the publisher's machine: its values are written into each record or layout record when the file is published, and folders never appear in the catalog.

### Trees and sync

The records and tombstones trees of each branch are Merkle search trees keyed by ContentID. A key's level is the number of leading zero 4-bit digits of `BLAKE3-derive-key("kimquy-catalog-tree-level-v1", key)`, so about one key in 16 rises a level. A node holds the keys of one level in order with their encoded entries, and between them points to the subtree of the keys in that gap, rooted at the highest level among them. The shape therefore depends only on the keys, so two nodes with the same records have the same root whatever order the records were added in, and a publisher changes a record by reading and writing only the nodes on its path. Nodes are addressed by the BLAKE3 hash of their encoding, and a reader checks every node's hash, key order, key levels and key ranges. A node syncs a catalog by merging the heads it gets from the DHT and from the catalog's holders, keeping only what verifies, then walking both trees of each current branch version from the roots and fetching from holders only the nodes it does not have; it checks each tree whole before keeping any of its nodes, and keeps the merged head only once it holds every tree it names, so the catalog it reads is always whole. It can prove that a record is or is not in a version with the nodes on one path. A record takes a few hundred bytes, so a catalog of a million files is a few hundred MB.

### Key rotation and recovery

- **Adding or removing a signer** (`kimquy signer`, [publishing from several nodes](production.md#publishing-from-several-nodes)): the owner publishes a header with a changed `signers` list. A removed signer goes to `revoked` with the last branch `seq` whose content stays; for a signer that left normally this is its latest version. Nodes ignore branch versions after that `seq`. A head holds only the current version of each branch, so after a theft of a signer key the owner sets it to 0, which drops the whole branch.
- **Rotating a signer key:** add the new key and revoke the old one in the same header.
- **Rotating the owner key** (`kimquy catalog rotate-owner`): the owner sets `successor` in one last header signed by that key; later headers are signed by the successor, and nodes check the chain of handoffs back to the genesis owner key.
- **Handing the catalog to another node** (`kimquy catalog transfer`, [handing a catalog over](production.md#handing-a-catalog-over)): the same last header names the key of the other node as `successor` and as a signer, and moves the key of the former owner to `revoked` with its latest branch `seq`, so one signature gives the catalog away and keeps its files.
- **Lost or stolen owner key** (`kimquy catalog recover`, [creating a catalog and the recovery key](production.md#creating-a-catalog-and-the-recovery-key)): the recovery key signs a reset that names a new owner key, the last valid header `seq`, the KeyID of the next recovery key and its epoch (1 for the first reset, then one more for each). Nodes apply resets in epoch order, each signed by the recovery key the previous epoch named, and drop handoffs and headers after that `seq` signed by earlier owner keys, so nothing a thief signed with the stolen key counts. The new owner publishes a header with the reset. A recovery key is spent once it has signed a reset, and the commands refuse it from then on; a copy of it can still sign a later reset of the same epoch, which nodes follow, so destroy spent keys.
- **Which owner key counts:** ownership starts with the genesis owner key; resets apply first, then the handoffs after the last reset, in `seq` order. The current header is the highest version signed by the resulting owner key, or the last handoff header while the successor has not signed one.

## Licensing

Every record states its license. Publishing a file needs one.

- **Folder default:** `default_license` in a publish folder's `[[folder]]` table applies to every file in it; a per-file `.kimquy.toml` sidecar overrides it ([publish folders](production.md#publish-folders)).
- **From the archive:** `kimquy publish --license-from arxiv:<id>`, `gutenberg:<number>` or `commons:<file name>` asks that archive and takes the license, the title and the credit it states; `--title` and `--attribution` win over them. arXiv states the license of a paper's latest version. Project Gutenberg's statement holds for the US alone, and the record says so. A statement that names no open license, such as arXiv's own distribution license or a public-domain mark that names no country, is refused, so the publisher checks the work and gives `--license`. The archive sees the request; a relay-only node sends it through `sources.http.proxy` or not at all.
- **Own work:** `LicenseRef-own-work` for people sharing their own writing without choosing an open license yet.
- **Unclear license:** `unknown` can still be published, but by default only the publisher's own node keeps it. Other nodes do not auto-replicate it unless their operator opts in.

| License | Publish | Auto-replicated by other nodes (default) |
| --- | --- | --- |
| CC0, CC-BY, public domain | Yes | Yes |
| Other CC (NC, ND, SA) | Yes | Yes, if the node allows that kind |
| `LicenseRef-own-work` | Yes | No, unless the node opts in |
| `unknown` | Yes | No, unless the node opts in |

## Search

- **Local index:** the client builds a full-text index with Tantivy from the merged view of every subscribed catalog. Queries never leave the machine. Millions of metadata records fit in a few GB of index. The index is a cache rebuilt from the catalogs, kept in a folder named after its layout version, so losing it loses nothing. The node updates a catalog's changed entries when its head changes, indexes directories by the catalogs they list, and drops the entries of catalogs it stops following. `kimquy search` opens the index read-only, so it works while the node runs.
- **Fields:** `title`, `authors`, `description`, `path` (file names included) and `identifiers` are searched as text; `language`, `license`, `media_type`, `date`, `size` and the catalog are filters. Every typed word must match, and matching ignores case and accents, so `nguyen du` finds `Nguyễn Du`.
- **Command:** `kimquy search <query> [--catalog <catalog-id>] [--license <id>] [--lang <tag>] [--type <media-type>]` lists matches with title, license, size, path and catalog.
- **Metadata-only subscriptions:** a catalog with `storage.quota = 0` ([configuration](configuration.md#storage)) is synced and searchable, and its files open on demand, but the node holds none of its shards and publishes no holder record for it. Reading and searching need no disk beyond the catalog itself, a few hundred MB for a million files.
- **File contents:** with `search.index_content` on ([configuration](configuration.md#search)), globally or per catalog, the index also takes the text of files the node has whole on disk: pinned files, imported files and its own published files. It reads plain text (`text/*`, in UTF-8 or UTF-16), HTML and XML without tags, scripts and styles, and the text layer of PDF files of up to 512 MiB, taking at most 16 MiB of text from a file. `kimquy run` reads each PDF file in a process of its own with a time limit of one minute, since the files come from any publisher and a malformed one may break the parser; a PDF file of scanned pages has no text to read. A node reads contents for up to five minutes in each upkeep round, so a large collection is indexed over several rounds. A file enters the index when the node has it whole and its contents leave the index when the node releases it. A word in the contents ranks a file lower than the same word in its record. Searching the contents of every file in the network would need a central index, so Kimquy does not offer it; a gateway may.
- **Gateways:** anyone can run a web search gateway over public catalogs. A gateway is a front, not a data source, so losing one does not lose the ability to search.

## Finding catalogs

There is no central list of catalogs. A **directory** is an ordinary catalog whose header sets `kind = "directory"` and whose records describe other catalogs instead of files: a CatalogID with its name, description, languages, homepage, `added` and `time`, keyed by CatalogID. Like every record, a directory entry carries a license, which covers the entry text and is `CC0-1.0` by default. Anyone can publish a directory, for example a library association listing its members' catalogs. A user subscribes to the directories they trust, browses them with `kimquy catalog list --directory <catalog-id>` and `kimquy search --catalogs <query>`, and subscribes to listed catalogs from there. A directory lists catalogs but never subscribes anyone to them. Organizations also publish their CatalogIDs on their website or in DNS TXT ([Sybil and poisoning resistance](network.md#sybil-and-poisoning-resistance)). A node publishes one with `kimquy catalog create --kind directory` ([directories and blocklists](production.md#directories-and-blocklists)).

## Removal and complaints

- A publisher issues a signed tombstone for a ContentID in its own catalog. Nodes subscribed to that catalog drop that catalog's reference to the content, and delete the shards that no other subscribed catalog references. A later record for the same ContentID restores a file removed by mistake ([merged view](#merged-view)).
- A tombstone never affects other publishers' catalogs. Otherwise anyone could list someone else's ContentID in a new catalog and tombstone it to remove it from the network.
- For wider removal, an operator may follow signed blocklist feeds from parties they trust. A feed is an ordinary catalog whose header sets `kind = "blocklist"`; each record names a blocked ContentID with a `reason` (as for tombstones), an optional `note`, a license for the entry text (`CC0-1.0` by default) and `time`, and a tombstone lifts the block. Feeds therefore share catalog keys, signers, rotation, sync and the merged view. Like catalogs, nodes follow only the feeds they choose, and a node refuses a ContentID that its local blocklist or any feed it follows lists. A node publishes one with `kimquy catalog create --kind blocklist` ([directories and blocklists](production.md#directories-and-blocklists)).
- Each catalog's header names a contact address for copyright complaints.
- Each node keeps a local blocklist: it refuses to store or serve a ContentID whatever catalog lists it, to comply with local legal requirements.
- `blocklist.local` lists the ContentIDs a node refuses, and `blocklist.feeds` the feeds it follows ([configuration](configuration.md#blocklist)). The node syncs each feed every upkeep round, releases a blocked file's shards and whole file, fetches none, serves none and answers no `held` request for it, and refuses to read, import or publish it.
- A node can restrict itself to an allowlist of licenses (for example CC0 and CC-BY only). By default the allowlist excludes `unknown` and `LicenseRef-own-work`.
