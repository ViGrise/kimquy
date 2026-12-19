# Replication

Each node subscribes to the catalogs it chooses and holds shards of them within the quota it sets. No one is forced to hold data they did not choose. The placement function and the audit protocol are in the [specification](spec.md#5-placement).

## Subscriptions

- **Subscriptions:** a node follows a CatalogID (a university's catalog, an open data archive). New catalog versions bring new content lists. A subscription with a zero quota is metadata only: searchable and readable, with no shards held ([search](catalogs.md#search)).
- **Storage policy:** each catalog has its own quota; the node takes no more shards of a catalog once its quota is used up, and reports them as over quota.

## Durability target

Every group keeps all its shards on different nodes. With the default coding of 10+30 ([erasure coding](storage.md#groups-and-erasure-coding)), 40 shards on 40 nodes, a group survives 30% of its holders failing at the same moment with probability about 1 - 8e-10, and a 1 TB collection survives intact with probability about 0.9999. Three full copies at 3x lose a group in the same event with probability 0.027. A publisher may declare other coding parameters for its catalog ([publisher parameters](configuration.md#publisher-parameters)). A catalog with fewer holders than shards per group cannot reach the target; `kimquy catalog needs` lists such catalogs, and the publisher's node raises an alert for its own ([monitoring](production.md#monitoring)).

`kimquy catalog status <catalog>` shows, as the node sees them, each holder with its capacity, the country and network it declares and is counted under, and its audit standing, and the files with a group below its target, with the fewest live shards of any group and whether a source is needed; it asks every holder about every file.

## Placement

Weighted rendezvous hashing. For each shard, every holder of the catalog draws `x`, the first 8 bytes (little-endian) of `BLAKE3-derive-key("kimquy-placement-v1", NodeID ‖ ContentID ‖ group ‖ shard index)`, with the group as 4 and the index as 2 big-endian bytes, and scores `capacity / -log2(x / 2^64)`. Shards are assigned in index order, each to the highest-scoring holder that holds no shard of the group yet and stays within the [diversity limit](#diversity-limit); equal scores go to the higher NodeID. The logarithm is computed in integers with 32 fractional bits and scores are compared by cross-multiplication, so every implementation computes the same placement; the test vectors are in `tests/vectors/placement-v1.json`. Anyone with the holder records computes the placement, so finding a shard needs no lookup per file, and a holder leaving moves its own shards and on average about one more per group. Because views of the holder set differ and shards move, a node also answers a `held` query with the shards of a file it can serve ([fetch protocol](network.md#fetch-protocol)), and replication counts and finds shards by these answers.

## Diversity limit

No country and no network (autonomous system) holds more than a share of a group's shards that the catalog sets, by default 25%: 10 of 40, so losing one whole country or provider still leaves 30. The share is rounded down, with at least one shard. Placement skips a holder that would break the limit.

### Declared and checked locations

A holder declares in its holder record the country and network of its first direct address that its IP data knows; a relay-fronted holder declares those of its home relay, because peers see its relay and its own location cannot be checked. A node with IP data (`ip_data.country_file`, `ip_data.network_file`, [configuration](configuration.md#ip_data)) checks declarations: it looks up the address a holder's packets come from on a direct path, or the relay of a holder whose address record lists no direct address, and counts the holder under what it sees wherever that differs from the declaration. A holder that declares none is not limited until a node sees where it is. A holder that lists direct addresses but is reached only through a relay keeps its declaration until a direct path opens. A node whose relay connections go through a pluggable transport resolves no relay name, so a censor does not see it ask for one, and neither declares nor checks a relay's location. Views can differ, between nodes with and without IP data or with IP data of different months, which places some shards differently on different nodes; the `held` answers let nodes find shards across such views, and each holder that only some nodes place can leave one shard of a group missing, which the share of shards above the healing threshold allows for. The IP data that the project recommends is named in [Running a node](production.md#ip-data-files).

## Holding

A holder that lacks a shard placement assigns it asks the catalog's holders which shards of the file they hold, and fetches the shard from one that has it. A holder has 30 seconds to send a shard, since one that keeps the whole file may have to compress and encode the group first. A holder that says it has a shard and does not send it is passed over for that shard: the node asks the next one, or rebuilds the shard from others of its group, so false claims cannot hold up replication. A holder keeps a shard placement moved elsewhere until the new holder passes an audit for it, and a shard placement assigns to no holder while the group would fall below its healing threshold without it, so a shard is never dropped before the group can spare it. When no holder has an assigned shard, the group is healed as below. Files that leave the merged view, by tombstone or otherwise, are released from the store.

## Sharing what a node read

A node keeps the data shards of each file it reads with `kimquy get` and serves them to others, so a file spreads as it is read. They stay in a store of their own, the folder `shared`, within `sharing.cache`; the files read longest ago go first. A node that gives the catalog no space announces itself as a holder with capacity 0: others ask it for shards, at most 8 such nodes each, and after the holders that give space. Because it may drop a file at any time, placement assigns it nothing, nobody audits it, and its shards do not count toward a group's live shards.

Sharing follows the same rules as holding: only files of catalogs the node follows, under a license `licenses.allow` accepts, and until a tombstone or the blocklist removes them. Anyone can ask the node which shards of a file it has and so learn what it read; `sharing.reads = false`, globally or per catalog, keeps reads private. A file read through BitTorrent is also [seeded for a while](sources.md#bittorrent).

## Self-healing

The live shards of a group are the distinct shards that its holders say they hold, counting only holders that have passed an audit of this node, so claims alone cannot keep a group from being healed, and counting each holder once: a node with several shards of a group, such as a whole file, is one node to lose, so it covers one shard (a maximum matching of holders to the shards they hold). Shards are fetched from any holder, since each is checked against the layout record. While they reach the healing threshold of the file or its catalog (by default 90% of the shards, 36 of 40), or every placed shard when the catalog has fewer holders than that, a lost shard is left alone. Below it, one holder rebuilds: of the holders that answered, the one placement assigns the lowest-numbered lost shard. It fetches as many shards as the data shard count from holders that hold them, rebuilds the group, and keeps its own shard and every lost shard assigned to a holder that answered; those holders fetch theirs from it. Waiting for the threshold and rebuilding all missing shards together costs one fetch of a data-shard-count of shards per repair, where repairing each loss at once would cost that many shards per lost shard. At the default threshold of 36 live shards a group still survives another 30% loss with probability about 1 - 3e-8. A group with fewer live shards than its data shard count is rebuilt from [external sources](sources.md#healing).

### Healing bandwidth

An operator caps the traffic with `healing.bandwidth`: the bytes per second that the node's replication of a catalog fetches, shards and source bytes alike, so healing takes longer on a slow link and leaves room for readers.

## Audits

An audit checks that a node still holds a shard without the auditor holding it. It relies on BLAKE3 being a Merkle tree over 1 KiB chunks: the shard hash in the [layout record](storage.md#layout-record) is the root, so any chunk can be proven against it.

1. **Who audits:** any node subscribed to the catalog. It already has the layout records and the holder records, so it computes which shards each holder should keep.
2. **Budget:** each holder receives in total the number of audits a day that the catalog sets, by default about 20, from auditors chosen at random. Each audit names one shard picked at random from the shards the holder says it holds of a file picked at random, so every shard a holder claims, and counts toward live shards, can be challenged; a holder that claims the whole group is challenged for a data shard, because it computes the parity shards from those; a holder that does not answer fails. At the default, the audit traffic of a holder stays at about 260 KB a day however much it stores, and a holder that has dropped 10% of its shards fails at least one audit on about 88% of days.
3. **Challenge:** the auditor picks 8 distinct chunk indices in the shard with fresh randomness and sends them, with a 16-byte nonce that the response echoes, on the protocol `kimquy/audit/1`, one challenge per stream.
4. **Response:** the holder returns each chunk as a `bao` slice: the shard length, the parent hashes from the shard hash down to the chunk, and the chunk. The holder builds proofs by rehashing the shard on demand, so it stores no extra tree. For a 1 MiB shard a response is about 8 × (1 KiB + 10 × 64 bytes).
5. **Check:** the auditor verifies every chunk against the shard hash in the layout record.
6. **Deadline:** a response must arrive within 5 seconds, which allows for one relay hop, so relay-fronted nodes are audited under the same rule.
7. **Result:** an audit passes only if every chunk verifies before the deadline. A holder that fails is challenged again in each of the auditor's next rounds, and after 3 failures in a row it loses standing with that auditor for 24 hours, so one dropped packet does not trigger repair; a pass clears the failures. Results feed the auditor's local reputation ([Sybil and poisoning resistance](network.md#sybil-and-poisoning-resistance)). A holder counts toward durability targets after it has passed an audit of the node counting, which audits each holder it has not yet seen pass in every round; a holder whose audits keep failing loses that standing, and its shards stop counting, which triggers self-healing elsewhere. A holder that went away stops counting within 24 hours in any case, when its [holder record](network.md#discovery) expires, so a machine that is off for a night causes no repair.
8. **Timing:** audits come at random times so holders cannot predict them.

Limit: an audit proves the node can produce the chunks, not that it stores them. A node that keeps nothing can rebuild challenged chunks on demand from other shards of the group, as many as the data shard count, because Reed-Solomon works byte by byte across shards, at that many times the response size per audit. This only moves the cost to other honest holders, and it shows up as a node that fetches far more than it serves. Proofs of replication, as in Filecoin, would close the gap at a large compute cost, which volunteer nodes cannot afford.

Audit challenges and responses are on-wire formats: they are versioned by the protocol name and covered by the test vectors in `tests/vectors/audit-v1.json`.
