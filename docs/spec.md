# Kimquy formats and protocols, version 1

This document specifies every Kimquy format that is written to disk for other nodes or sent between nodes, and the protocol between a node and its source plugins, so that other implementations and plugins can interoperate. The test vectors in `tests/vectors/` are normative: an implementation conforms when it produces and accepts exactly the bytes they hold. Where this text and a vector disagree, the vector is right and this text is a defect.

## 1. Conventions

- **Hash:** BLAKE3 with a 32-byte output. `BLAKE3-derive-key(context, input)` is BLAKE3 in key derivation mode with the given context string.
- **Hexadecimal:** identifiers shown to people (ContentID, CatalogID, LayoutID) are 64 lowercase hexadecimal digits.
- **Integers** in fixed-width binary fields are big-endian unless this document says otherwise.
- **Deterministic CBOR:** every structure that is hashed, signed or sent is a CBOR map in the core deterministic encoding of RFC 8949, section 4.2.1: shortest integer encodings, definite lengths, and map keys sorted by their encoded bytes. Map keys are text. A receiver decodes and re-encodes a structure and refuses it unless the bytes are identical, so every structure has exactly one valid encoding and one hash. Optional fields are left out when absent; they are never encoded as null.
- **Extension keys:** a map key that starts with `x-` is an extension. Maps marked *open* keep extension entries they do not know and write them back unchanged; any other unknown key is an error. Maps marked *closed* refuse every key not listed here, because a key one node ignores could change what another node does.
- **Signatures** cover a structure without its `signature` field, encoded as above, together with a `domain`, the ASCII string named for each structure. The signature is then added to the map as `signature`. There are two kinds:
  - **Node signatures** (address records, holder records, ratings): Ed25519 over the bytes `domain ‖ canonical(unsigned map)`, verified with the strict rules of `ed25519-dalek`'s `verify_strict` (canonical encodings, no small-order keys).
  - **Catalog signatures** (headers, owner requests, resets, branch roots): Composite ML-DSA of [RFC 10073](https://www.rfc-editor.org/rfc/rfc10073) with `id-MLDSA65-Ed25519-SHA512`, over the message `canonical(unsigned map)` with `domain` as the context `ctx`. Both parts must verify, the Ed25519 part by the strict rules above. Vector: `tests/vectors/composite-mldsa65-ed25519.json`, from the RFC.
- **Size limits** are part of the format: a structure over its limit is refused.

## 2. Content

### ContentID

`ContentID = BLAKE3(original file bytes)`.

### Stored stream

The stored stream is the byte stream that is erasure-coded. It is one of:

- **`none`:** the original file.
- **`zstd-seekable`:** the original file cut into frames of 1 MiB (1,048,576 bytes) of original data, the last one shorter, each compressed as an independent zstd frame, followed by the seek table of the zstd seekable format in a skippable frame. The layout record names the libzstd version and the compression level, because libzstd produces the same bytes only for the same version and parameters.

A publisher chooses `zstd-seekable` when it saves at least the catalog's `compression.min_saving` percent of the original size, or when the catalog says to always compress; an empty file is always stored as `none`.

### Groups and shards

- The stored stream is cut into groups of `data × block_size` bytes, where `data` is the data shard count; the last group is shorter. A full group has at most 1 GiB. The block size is a power of two from 1 MiB to 16 MiB that the publisher chooses for each file and the layout record carries; readers take it from there. How a publisher's node chooses one is no part of the format ([shard size](storage.md#shard-size)). A stream of length 0 has no groups.
- Each group is coded into `data` data shards and `parity` parity shards. The shard size is `ceil(group length / data)`, at least 2, rounded up to an even number. Data shard `i` is bytes `[i × size, (i + 1) × size)` of the group, zero-padded to the shard size. Parity shards are the recovery shards of the Reed-Solomon code of `reed-solomon-simd` 3 (the Leopard algorithm over GF(2^16)) for those data shards. Any `data` shards rebuild the group.
- Shards are numbered within a group from 0: data shards first, then parity shards. A shard is named by `(ContentID, group, index)`, with the group a 32-bit and the index a 16-bit number.

### Layout record

A layout record describes how a file is stored. It is an open CBOR map:

| Key | Value |
| --- | --- |
| `format` | 1 |
| `content_id` | 32 bytes |
| `original_len` | integer |
| `codec` | closed map: `{name: "none"}` or `{name: "zstd-seekable", library_version: text, level: integer, frame_size: 1048576}` |
| `stored_len` | integer |
| `block_size` | bytes of a full shard: 1048576, 2097152, 4194304, 8388608 or 16777216 |
| `data`, `parity` | integers |
| `shard_hashes` | bytes: the BLAKE3 hash of every shard, 32 bytes each, group by group and in index order within a group |

`LayoutID = BLAKE3(layout record bytes)`. A receiver checks that the number of hashes matches the groups and shard counts the other fields imply. Vectors: `tests/vectors/layout-v1.json`, which encode files given by a seed and length and list the expected ContentID, stored length, LayoutID and shard hashes.

### Chunk proofs

A chunk proof shows that 1 KiB chunk `i` of an object belongs to the object whose BLAKE3 hash is known. It is the `bao` slice of bytes `[i × 1024, (i + 1) × 1024)`: the object length as 8 little-endian bytes, the parent nodes from the root down to the chunk, and the chunk. A proof is checked by decoding the slice against the hash; a chunk index at or past the object's chunk count is refused. Audits use chunk proofs over shards (section 5).

## 3. Catalogs

The genesis, resets, branch roots and catalog heads carry `format` 2, headers and owner requests `format` 3. Vectors: `tests/vectors/catalog-v3.json`, and `catalog-v2.json` with a header of format 2. ML-DSA signatures differ each time the same bytes are signed, so an implementation matches a signed vector when everything but the signature is equal and the signature in the vector verifies.

### Keys, genesis and CatalogID

- A public key is 1,984 bytes: the ML-DSA-65 key, then the Ed25519 key. A signature is 3,373 bytes: the ML-DSA-65 signature, then the Ed25519 signature. A secret key file holds 64 bytes: the ML-DSA seed, then the Ed25519 secret key. Both parts of a key are made for it alone.
- `KeyID = BLAKE3(public key)`. Structures hold a public key where it checks their signature, and a KeyID everywhere else.
- **Genesis** (closed): `format`, `owner` (the KeyID of the first owner key), `recovery` (the KeyID of the first recovery key).
- `CatalogID = BLAKE3(genesis bytes)`.

### Header

The header is an open map signed by the current owner key with the domain `kimquy-catalog-header-v3`, at most 256 KiB:

| Key | Value |
| --- | --- |
| `format`, `catalog`, `owner` | 3; the CatalogID; the public key of the owner, which signs |
| `seq`, `time` | version, starting at 1; seconds since the Unix epoch |
| `kind` | `"directory"` or `"blocklist"`; absent for a content catalog |
| `name`, `contact` | text, at most 256 and 512 bytes |
| `description`, `homepage` | optional text, at most 16 KiB and 2 KiB |
| `languages` | optional array of BCP 47 tags |
| `signers` | optional array of closed maps `{key, label}`: the KeyIDs of the keys allowed to publish a branch, at most 64 |
| `revoked` | optional array of closed maps `{key, root}`: the KeyID of a revoked signer and the BLAKE3 hash of the one branch root of it that still counts, signature included; without `root` nothing of it counts. At most 64 |
| `defaults` | optional publisher parameters (below) |
| `signature` | the signature of the owner |

**Publisher parameters** form a closed map whose keys are the option names: `coding.data`, `coding.parity`, `coding.block_size` (`"auto"`, or a block size in bytes), `healing.threshold`, `placement.max_share_per_country`, `placement.max_share_per_network` (percent, 1 to 100), `audits.per_holder_per_day`, `compression.codec` (`auto`, `none`, `zstd`), `compression.level`, `compression.min_saving` (percent), `bittorrent.create_torrent` (boolean). A healing threshold must lie above the data shard count and at most the total shard count of the coding in effect: in a header, the coding the map sets or the built-in 10+30; in a record, the coding of the file's layout record. A record is valid with any threshold of at least 2, and a reader that finds a threshold outside the range of the layout's coding uses the header's threshold if it fits, else 90% of the shards.

### Reset

A reset (closed map, at most 8 KiB) gives a catalog another owner key, and nothing else does. Fields: `format`, `catalog`, `epoch` (1 for the first reset, one more for each), `seq` (the last header version of the former owner), `owner` (the KeyID of the new owner key, from header version `seq + 1` on), `next_recovery` (the KeyID of the next recovery key), `recovery` (the public key of the recovery key that signs), `time`, `signature` with the domain `kimquy-catalog-reset-v2`. The KeyID of `recovery` must be the one in effect: that of the genesis for epoch 1, then the one the previous reset named. Of two resets with the same epoch, the one with the later `time` wins, then the one whose encoding has the higher BLAKE3 hash.

### Owner chain

A verifier applies resets in epoch order, each checked against the recovery KeyID in effect. The current header is the one with the highest `seq` that the owner key in effect signed, above the `seq` of the last reset. Of two headers with the same version, the one whose encoding has the higher BLAKE3 hash wins. An owner key cannot name its successor: a verifier that sees the catalog for the first time could not tell what the key signed while it was in use from what a copy of it signed later.

### Headers of format 2

A verifier takes headers of format 2, signed with the domain `kimquy-catalog-header-v2`, so catalogs made before format 3 keep their CatalogID and their header until the owner signs another. In them an entry of `revoked` is `{key, last_seq}`, and every branch root of the key up to that version counts. Their optional `successor`, a map that named the next owner key, has no effect.

### Owner request

A node that takes a catalog over gives its owner a file with an owner request (closed map): `format`, `epoch` (that of the reset that hands the catalog over), `next_recovery` (the KeyID of the recovery key the new owner made), `header` (the encoded first header of the new owner, signed with its key) and `signature` by the same key with the domain `kimquy-catalog-owner-request-v3`. The header is the current one with the next `seq`, the new owner in place of the former one among the signers, and the former one among the revoked with its current branch root. The owner's node checks that the request holds for the catalog as it is, and signs a reset that names both keys. The request is sent by the people involved, and no protocol carries it.

### Entries

Every catalog kind keeps entries keyed by 32 bytes:

- **Record** (content catalogs, open, at most 64 KiB): `content_id`, `layout_id`, `size`, `media_type`, `path`, `title`, `authors` (optional array of text), `date`, `language`, `description` (optional text), `identifiers` (optional map of text to text), `sources` (optional array of closed maps `{scheme, id}`), `license`, `replication` (optional publisher parameters for this file), `replaces` (optional ContentID), `added`, `time`. The key is the ContentID.
- **Directory entry** (directories, open): `catalog`, `name`, `description`, `languages`, `homepage`, `license`, `added`, `time`. The key is the listed CatalogID.
- **Block entry** (blocklists, open): `content_id`, `reason`, `note`, `license`, `time`. The key is the blocked ContentID.
- **License** (closed): `id` (an SPDX expression, `public-domain`, `LicenseRef-own-work` or `unknown`), and for `public-domain` also `basis` (text) and `jurisdictions` (an array of ISO 3166-1 alpha-2 codes, or `["*"]` for everywhere); `attribution` (optional text).
- **Tombstone** (open): `key`, `reason` (`copyright`, `legal`, `error`, `superseded`, `other`), `note` (optional), `time`. It removes the entry with that key.

### Trees

Each branch holds its entries and tombstones in two Merkle search trees keyed by the entry key, with the encoded entry as the value:

- The level of a key is the number of leading zero hexadecimal digits of `BLAKE3-derive-key("kimquy-catalog-tree-level-v1", key)`.
- A node (closed map, at most 16 MiB) is `{level, left, entries}`, where `left` is the optional hash of the subtree of keys below the first entry and `entries` is an array, in ascending key order, of closed maps `{key, value, right}` with `right` the optional hash of the subtree of keys between this entry and the next. Every key in a node has the node's level, and the keys of subtrees have lower levels.
- A node's hash is `BLAKE3(node bytes)`. The tree of a set of entries is unique, so two trees with the same entries have the same root hash however the entries were added.

### Branch root and catalog head

- **Branch root** (closed, at most 8 KiB): `format`, `catalog`, `signer` (the public key of the signer), `seq` (version, starting at 1), `time`, `records` (root hash of the records tree), `tombstones` (root hash of the tombstones tree), `signature` by the signer with the domain `kimquy-catalog-branch-v2`. The header in effect must name the signer's KeyID among its signers, or the hash of the root among its revoked signers.
- **Catalog head** (closed, at most 1 MiB): `format`, `genesis` (the genesis bytes), `headers` (the encoded current header), `resets` (the encoded resets that apply) and `roots` (the encoded current branch root of each signer the current header allows). Two heads merge by verifying the owner chain of the union of their headers and resets, then keeping the current header, the resets that apply and the current roots of both.

## 4. Network

Nodes connect with Iroh over QUIC. Each protocol is an ALPN; a request opens its own bidirectional stream. An answer starts with a status byte: 0 found, followed by the bytes; 1 not found, with nothing after it; 2 error, followed by at most 1 KiB of UTF-8 text.

### Fetch, `kimquy/fetch/2`

A request is a map with exactly one key, at most 1 KiB:

| Key | Asks for | Answer bytes |
| --- | --- | --- |
| `object`, `from` | the bytes whose BLAKE3 hash is these 32 bytes, a tree node or a layout record, from byte `from` on | the next 1,048,576 bytes; a shorter part, which may be empty, is the last. The parts together are checked against the hash |
| `shard` | closed map `{content_id, group, index}` | the shard, checked against the layout record |
| `head` | what the node knows of the catalog with this CatalogID | a catalog head |
| `held`, `from` | which shards of the file with this ContentID the node can serve of the groups from `from` on | a closed CBOR map: `runs`, an array of `[first, count, indices]` in ascending order, each saying that the node can serve the shards `indices` of each of the `count` groups from `first` on, and `next`, absent in the last part, the group the next part starts from. `indices` is a bitmap in bytes, where shard `i` is bit `i mod 8`, counted from the lowest, of byte `i / 8`, and the last byte is not 0. At most 2 MiB |

Vectors: `tests/vectors/fetch-v2.json`.

### DHT, `kimquy/dht/1`

- `NodeID = BLAKE3(public key)`. Distance is the XOR of two NodeIDs read as big-endian numbers.
- **Proof of work:** a 64-bit nonce is valid when `BLAKE3-derive-key("kimquy-dht-node-pow-v1", public key ‖ nonce as 8 little-endian bytes)` starts with at least 20 zero bits.
- **Address record** (closed, at most 2 KiB): `public_key`, `nonce`, `relay` (optional home relay URL), `addrs` (optional array of socket addresses as text, at most 8), `time`, `signature` with the domain `kimquy-dht-address-v1`. It is stored under the node's NodeID.
- **Holder record** (closed, at most 2 KiB): `catalog`, `public_key`, `nonce`, `capacity` (bytes; 0 for a node that gives no space and only shares files it read), `country` (optional ISO 3166-1 alpha-2 code), `network` (optional text, at most 64 bytes), `time`, `signature` with the domain `kimquy-dht-holder-v1`. It is stored under the CatalogID.
- Records expire 24 hours after `time`; a record more than 10 minutes in the future is refused.
- **Request** (closed): one of `ping: true`, `find_node: <32-byte target>`, `find_value: {kind, key}` or `store: {kind, key, value}`, where `kind` is `address`, `holder` or `head`; plus `from`, the sender's encoded address record. At most 2 MiB.
- **Answer** (closed): `from`, `nodes` (encoded address records close to the key), `values` (values stored under the key), `stored` (true when a store was kept). At most 4 MiB.
- **Invite:** `kimquy1:` followed by the address record in unpadded base64url.

Vectors: `tests/vectors/dht-v1.json`.

### Audit, `kimquy/audit/1`

- **Challenge** (closed): `shard` (closed map `{content_id, group, index}`), `chunks` (1 to 16 chunk indices), `nonce` (16 bytes).
- **Answer** (closed): `nonce` (the challenge's), `proofs` (one chunk proof per challenged chunk, in order; section 2).
- The auditor checks every proof against the shard hash in the layout record. An answer must arrive within 5 seconds.

Vectors: `tests/vectors/audit-v1.json`.

### Work, `kimquy/work/1`

A holder may ask readers for work while they queue. A node that does not offer this protocol asks for none.

- **Ask:** the closed map `{ask: true}`. The answer is found with an offer while the holder wants work from this reader, else not found.
- **Offer** (closed): `challenge` (32 bytes the holder can recognize as its own, for this reader), `minute` (minutes since the Unix epoch), `bits`.
- **Proof:** the closed map `{proof: {offer, nonce}}`. A 64-bit nonce solves an offer when `BLAKE3-derive-key("kimquy-reader-work-v1", challenge ‖ reader's public key ‖ nonce as 8 little-endian bytes)` starts with at least `bits` zero bits. The answer is found, with no bytes, when the holder takes the proof; it takes each offer once and for at most 2 minutes.
- A reader declines an offer of more than 26 bits.

Vectors: `tests/vectors/work-v1.json`.

### Ratings, `kimquy/ratings/1`

- **Request:** the closed map `{ratings: true}`. The answer is found with the node's ratings, or not found when it shares none. A node names no holder that it knows only from catalogs it has not announced that it holds.
- **Ratings** (closed): `signer` (the node's public key), `time`, `holders` (at most 4096 pairs `[public key, since]` in ascending order of the key, where `since` is when the holder began to pass the signer's audits and is not after `time`), `signature` with the domain `kimquy-ratings-v1`.
- Ratings expire 7 days after `time`; ratings more than 10 minutes in the future are refused, and a pair that names the signer does not count.

Vectors: `tests/vectors/ratings-v1.json`.

### Profile, `kimquy/profile/1`

- **Request:** the closed map `{profile: true}`. The answer is found with the node's profile, or not found when its operator chose no name.
- **Profile** (open, at most 2 KiB): `name`, 1 to 64 Unicode scalar values that neither start nor end with whitespace. A node refuses a name with control characters, or with characters that show nothing or reorder the text around them: U+00AD, U+034F, U+061C, U+115F-1160, U+17B4-17B5, U+180B-180F, U+200B-200F, U+2028-202E, U+2060-206F, U+3164, U+FE00-FE0F, U+FEFF, U+FFA0, U+FFF0-FFFB and U+E0000-E0FFF.
- The profile carries no signature: the connection proves the key of the node that answers. A node that does not speak the protocol has no name.

Vectors: `tests/vectors/profile-v1.json`.

## 5. Placement

Every node that knows a catalog's holders computes the same placement from the same holders. A holder is its NodeID, its capacity, and the country and network it counts under: those its holder record declares, or those a node saw where it checks declarations with IP data ([replication](replication.md#diversity-limit)).

- For shard `index` of group `group` of file `content`, a holder's draw `x` is the first 8 bytes, read little-endian, of `BLAKE3-derive-key("kimquy-placement-v1", NodeID ‖ ContentID ‖ group as 4 bytes ‖ index as 2 bytes)`.
- `L = -log2(max(x, 1) / 2^64)` in fixed point with 32 fractional bits: with `s` the number of leading zero bits of `x`, take `y` as `x << s` shifted right by one bit, a Q62 number in `[1, 2)`, and a result of 0; repeat 32 times: set `y = y² >> 62` in 128-bit arithmetic and shift the result left by one bit; when `y ≥ 2^63`, halve `y` and set the result's lowest bit. Then `L = (s + 1) × 2^32 − result`.
- A holder scores `capacity / L`. Scores are compared without division: holder A beats B when `capacity_A × L_B > capacity_B × L_A`, in 128-bit arithmetic; equal scores go to the higher NodeID. Holders with capacity 0 get nothing.
- Shards are assigned in index order, each to the best holder that holds no shard of the group yet and keeps within the diversity limits: no country and no network may hold more than `floor(shards × percent / 100)` shards of the group, and at least 1. A holder with no country or network is not limited on that count. A shard no holder can take stays unassigned.

Vectors: `tests/vectors/placement-v1.json`, with `neg_log2` samples, one draw, and the placement of three groups on twelve holders.

## 6. Source plugins

A source plugin is a program that the operator installs and names in `sources.<plugin>.command`; it reads files from a kind of external source that Kimquy does not build in. The node starts the program without arguments and writes requests to its standard input; the program writes one reply to its standard output for each request, in order. Its standard error goes to the node's log.

- **Messages:** each request and each reply is one JSON object on one line, in UTF-8, ended by a line feed. A reply is at most 64 KiB. Members of a reply that the node does not know are ignored, and a plugin ignores request members it does not know. The node writes request members in sorted order; a plugin must not depend on the order.
- **Errors:** any reply may be `{"error": "<text>"}` instead. The request fails, and the program keeps running.
- **Hello:** the first request is `{"op": "hello", "versions": [1]}`, listing the protocol versions the node speaks. The reply is `{"version": 1, "schemes": [...], "ranges": true|false}`: the version the program chose, the identifier schemes it reads (at least one) and whether it serves any byte range or only whole files from their start.
- **Length:** `{"op": "length", "id": "<identifier>"}` asks for the length in bytes of the original file the identifier names. The reply is `{"length": <bytes>}`.
- **Read:** `{"op": "read", "id": "<identifier>", "start": <first byte>, "end": <byte after the last>, "path": "<file>"}` asks for bytes `[start, end)` of the original file. The program creates the file at `path`, an absolute path in a folder of the node, writes exactly those bytes to it, closes it and replies `{"ok": true}`. Binary data never passes through JSON.
- **Failures:** the node stops the program when it closes its output, sends a line that is not a reply, writes a different number of bytes than asked, or stalls: no reply for 60 seconds while the file at `path`, if any, does not grow. The node starts the program again for its next request and refuses it if its hello reply differs. Every byte a plugin returns is checked against the layout record or the ContentID, so a plugin cannot make a node accept wrong data.

Vectors: `tests/vectors/plugin-v1.json`, with the request lines the node writes and example replies.

### Torrents

The torrent a publisher creates for a file is a BitTorrent v1 single-file torrent whose bencoded info dictionary holds exactly `length` (the file's length in bytes), `name` (the file's ContentID in lowercase hexadecimal), `piece length` and `pieces` (the SHA-1 of each piece, the last one shorter), with keys in sorted order. The piece length is the block size of a file stored as `none`, and of a compressed file the block size its publisher's node would choose for the original file stored as `none` ([shard size](storage.md#shard-size)). The infohash is the SHA-1 of that dictionary, and the record lists it as the `btih` source of the file in lowercase hexadecimal. The torrent file is a dictionary holding only `info`.

Vectors: `tests/vectors/torrent-v1.json`, with files of three lengths, their ContentIDs and infohashes.

## 7. Versions

A change to any format here takes a new format number or a new ALPN, and new test vectors. New optional fields go in open maps as `x-` extensions, or in a new version.
