# Storage

Files are compressed when that helps, erasure-coded and addressed by hash, so any node can serve them and readers verify every byte. The byte-level formats are in the [specification](spec.md#2-content).

## ContentID

The BLAKE3 hash of the original file. This is the same hash iroh-blobs uses. BLAKE3 is itself a Merkle tree, so `bao` proofs can show any range of a hashed object against its root; [audits](replication.md#audits) use this inside shards.

## Compression

When the publisher's node adds a file, it compresses it with zstd in the seekable format (independent frames of 1 MiB of original data, then a seek table in a skippable frame) and keeps the result only if it saves at least the configured minimum, by default 10%; otherwise the file is stored as it is. The encoder is the reference C library libzstd through the `zstd` crate, at the level the publisher sets (`compression.level`, by default 19), and `zeekstd` writes the seekable format. Both use the same `zstd-safe` and `zstd-sys` crates, so one libzstd is linked; all are BSD-licensed. Standard zstd tools read the result. Text, HTML, CSV and uncompressed web archives shrink several times; PDF, images, video and `.warc.gz` files already are compressed and stay as they are. Seekable frames let a reader decompress only the frames that cover the range it reads.

libzstd gives the same output for the same version and parameters, but not across versions, so the layout record names the encoder, its version and the level. Kimquy builds the bundled libzstd source of a pinned `zstd-sys` release, never a system copy, and test vectors fail if an upgrade changes the output; changing the encoder version is a format version change. The ContentID, the compression format, the group size, the coding parameters and the layout record encoding are on-disk and on-wire formats: they are versioned and covered by test vectors.

## Groups and erasure coding

The stored stream (compressed or original) is cut into groups of one block per data shard: 10 MiB with the default 10 data shards and the smallest block, 1 MiB. The last group of a file is usually shorter.

Each group is Reed-Solomon coded into data and parity shards; the catalog sets the counts, by default 10 data + 30 parity. Shard size is the group length divided by the data shard count, rounded up to an even number of bytes, so a short group is never padded to a full one. Any set of shards as large as the data shard count reconstructs the group. At the default the network stores 4x the stored stream, and each holder keeps at most one shard of a group, a tenth of it. Every file is coded this way, however small: whole copies would need 18 copies to match the default [durability target](replication.md#durability-target).

### Shard size

A full shard holds one block, and `coding.block_size` sets its size for a catalog, a folder or a file: `auto`, the default, or 1, 2, 4, 8 or 16 MiB. With `auto` the publisher's node takes the smallest block that cuts the stored stream into 64 groups or fewer. At the default coding:

| Stored stream | Block |
| --- | --- |
| up to 640 MiB | 1 MiB |
| up to 1.25 GiB | 2 MiB |
| up to 2.5 GiB | 4 MiB |
| longer | 8 MiB |

Larger blocks mean fewer shards to place, count and list, and layout records that take less memory. They cost memory while a group is encoded, about 40 blocks per thread at the default coding, and a reader of a small range fetches a larger group. `auto` therefore stops at 8 MiB, and earlier where a group with its parity would take more than 320 MiB. A compressed file keeps 1 MiB blocks with `auto`, because a node with the original compresses the frames of a group again to make a shard of it. The layout record carries the size, so files of any size live side by side in a catalog, and a file keeps the one it was published with.

## Layout record

Per ContentID, the codec, the stored stream length, the coding parameters and the BLAKE3 hash of every shard of every group. `LayoutID = BLAKE3(layout record)`, and the catalog record signed by the publisher carries both ContentID and LayoutID. Every shard, parity shards included, is verified against the layout before it is used or stored, and audits check shards against it. A record takes about 1.3 KB for each group at the default coding, 16 MB for each TB of a file in 8 MiB blocks, and it is fetched in parts, so the length of a file is limited by the memory for its record alone; a node keeps the records it used last in memory, up to 128 MiB, and reads the others from the store folder when it needs them. A reader that has read a whole file also checks the decompressed bytes against the ContentID, which catches a layout that does not match its file.

## Whole files on a node

A node that holds a complete file (a pinned file, or a publisher's own file) uses no more disk for it than the file's own size. It keeps one copy of the stored stream, or for the publisher the original file in the publish folder, and no shard copies or hash tree beside it. Data shards are contiguous slices of the stored stream, so the node serves them from it and computes parity shards when asked, verifying both against the layout record. The publisher's node regenerates compressed groups from the original with the encoder named in the layout record; if its encoder produces other bytes, the node keeps the compressed stream, which is smaller than the original.

## Store folder

The store folder holds everything a node keeps, in plain files that standard tools back up and check. The `redb` index is a cache over these files: a node that loses it rebuilds it without the network.

```text
store/
  layouts/<LayoutID>     layout records of the files the node holds
  owners/<ContentID>     the owners (subscribed catalogs, by CatalogID, or pins) that keep a file
  shards/ab/cd/<hash>    shards of full groups, named by their BLAKE3 hash
  packs/<n>.pack         shards of short groups, appended as hash, length and bytes
  files/<path>           whole files, under the path of their catalog record, or with the start of the ContentID in the name when another file has that path
  catalogs/heads/<CatalogID>  the verified head of each catalog the node knows
  catalogs/approved/<CatalogID>  what the operator approved of each followed catalog
  catalogs/nodes/ab/<hash>  catalog tree nodes, named by their BLAKE3 hash and shared by catalogs
  index.redb             index rebuilt from the folders above
  node.key, node.pow     the node's secret key (readable by its owner only) and proof-of-work nonce
  control                port and cookie of the running node's control channel (readable by its owner only)
  torrents/<ContentID>   torrent files of published files, recreated from the file when missing
  torrents/swarm/        torrent files fetched for seeding shards, by infohash
  bridge/<transport>/    keys of a bridge this store runs (`kimquy bridge`)
  cache/<ContentID>-<n>  groups read through mounts, each after its BLAKE3 hash
  keys/<CatalogID>/signer.key  this node's key in a catalog another node owns (owner-readable only)
  keys/<CatalogID>/owner.key  owner key of each catalog this node publishes (owner-readable only); a key about to replace it waits in `owner-next.key`
  keys/<CatalogID>/recovery  KeyID of the recovery key of a catalog this node publishes, where the node wrote it, and when a copy was checked; never the key
  declared/<CatalogID>/  licenses declared for files, by ContentID, and for folders inside publish folders, by path
  uploads/<id>.part      files on their way from a browser, removed once they are published or a week after the last piece
  shared/                shards of files this node read, a store folder of its own
  standing               what this node's audits found of other holders
  ratings/<public key>   signed ratings of the nodes the operator trusts
  peers                  peer cache: address records of recent contacts
  logs/                  a log file for each day (`log.folder`)
  search/v<version>/     local search index, rebuilt from the catalogs
```

- **Shards:** identical shards are stored once. A shard file or pack entry is checked against its hash when read, and the store forgets a shard that fails, so self-healing replaces it. Packs keep short shards at their exact size; a pack whose deleted entries pass half its size is rewritten.
- **Whole files** (files published with `kimquy publish`, files taken by `kimquy import`, and pins with `storage.pin = "full"`; [configuration](configuration.md#storage)) are the files themselves, under readable paths, like a BitTorrent download folder: any program opens them. A whole file replaces the shards of it the node held. The node serves shards from it: data shards are slices of the stored stream, parity shards are computed on request, and for a compressed file the stored stream is regenerated frame by frame with the encoder the layout names. The node notices a whole file that changed, by size and modification time, and then by its hash; the node stops serving a changed file, leaves it where it is and fetches the file again.
- **Linked files:** files in a publish folder stay where they are; the index records each one's path, size and modification time, and the node serves shards from it as from a whole file ([publish folders](production.md#publish-folders)). A reindex keeps these entries, since the store folder holds no copy to find, and the node never deletes a linked file.
- **Owners:** a file stays while any owner keeps it. When the last owner releases it, its shards, whole file under `files/`, layout record and owner list are deleted.
- **Recheck:** a reindex rebuilds the index from the folder, like a BitTorrent recheck: it reads the layout records and owner lists, hashes every shard file, pack entry and whole file, and indexes what matches. The node runs it when it starts without an index, and `kimquy store reindex` runs it on demand. The store takes nothing in meanwhile. Shard files that no layout lists are removed, unless a layout record could not be read; whole files are never removed. What is missing is left to self-healing.
- **Catalog trees:** tree nodes of subscribed catalogs are stored once per hash. A node is written only after its whole subtree, so a stored node always means its subtree is there, and syncing a new version fetches only what is missing ([trees and sync](catalogs.md#trees-and-sync)).
- **One layout per file:** the store keys shards by ContentID, group and index, so it holds one layout per ContentID; a different layout for a ContentID it already holds is refused.
