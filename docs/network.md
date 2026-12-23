# Network

A node is a key pair. A new node joins through several independent paths, none mandatory. This page covers identity, connection encryption, node roles, discovery, the fetch protocol, bootstrap, the wire layer and the defenses against Sybil and poisoning attacks. The formats and protocols are in the [specification](spec.md#4-network).

## Identity

- Node: an Ed25519 key pair, which is also its Iroh endpoint key. `NodeID = BLAKE3(pubkey)`.
- Catalog: an owner key, one signer key per publishing machine and an offline recovery key, all unlinkable to node keys, and a CatalogID that survives key changes ([keys and identity](catalogs.md#keys-and-identity)).
- No accounts, registration or CA.

### Names

An operator may give its node a name (`network.name`), such as "City Library". Any node that knows the key can ask for it on the protocol `kimquy/profile/1` ([specification](spec.md#profile-kimquyprofile1)). Nobody checks a name and any node may take any, so the interfaces show it beside the start of the key, and placement, audits, ratings and trust go by the key alone. Names with characters that are not seen, or that reorder text, are refused on both sides.

A node asks for names only while its interface is open, at most 64 nodes at a time, and keeps them in memory: a name for six hours, and the lack of one for an hour. Names travel outside the DHT, whose messages carry address records that take no further fields.

## Connection encryption

Connections between nodes are QUIC with TLS 1.3, encrypted end to end, also when a relay forwards them. Each side proves its node key, and the connection keys come from a fresh key exchange.

| Part | Algorithm | Against a quantum computer |
| --- | --- | --- |
| Key exchange | X25519MLKEM768, a hybrid of X25519 and ML-KEM-768, offered first; X25519 and other elliptic curves for a peer without it | With the hybrid, recorded traffic stays unreadable |
| Signatures on catalogs ([keys and identity](catalogs.md#keys-and-identity)) | A hybrid of ML-DSA-65 and Ed25519 | Remain sound |
| Node keys and signatures on address and holder records and ratings | Ed25519, the key type of Iroh endpoints | Could be forged by whoever has such a computer while the record is valid, 7 days at most |
| ContentIDs, catalog trees and chunk proofs | BLAKE3, 256 bits | Remain sound |

The HTTP source, and the desktop app when it calls a node on another machine over HTTPS, offer the same key exchange. The server, or the HTTPS proxy in front of a node or relay, decides whether it is used.

### What others see

The encryption hides what nodes say, and not that they talk. This is what each party learns:

- **Whoever watches the network of a public node**, such as its Internet provider: the addresses and ports of both ends, when packets pass and how large they are. The first packets of a QUIC connection are encrypted with a key that the packet itself gives away, as the standard has it, so the name of the protocol in them is readable: `kimquy/fetch/2` for a transfer, `kimquy/dht/1` for a lookup. So are transport parameters that only Iroh sends. Node keys, ContentIDs, CatalogIDs and content are not readable. When it starts, a public node with a relay also sends the relay one plain HTTP request, with which Iroh looks for a login page in the way.
- **Whoever watches the network of a relay-fronted node:** an HTTPS connection to the relay, whose name is readable. A [pluggable transport](#pluggable-transports) hides the relay, too.
- **A relay:** the addresses and node keys of the nodes connected to it, which node talks to which, how much, and the name of the protocol, never the content.
- **The peer of a connection:** the node's key, its address on a direct path, and each catalog, file and shard it is asked for.
- **Anyone who asks the DHT:** the records under [discovery](#discovery): how to reach a node, and which catalogs it holds or shares. Anyone may also ask a node which files it can serve, among them the ones it [shares after reading](replication.md#sharing-what-a-node-read).

No setting makes a node impossible to detect. A public node is listed with its address, so hiding its packets would hide little. Relay-fronted operation with a transport hides most, and a long, large transfer still shows in the size and timing of the packets.

## Node roles

| Role | Address published | Purpose |
| --- | --- | --- |
| Storage node | In the DHT | Holds shards of subscribed catalogs; usually run by libraries, universities, volunteers. Public by default, or relay-fronted |
| Public relay | In the seed list and by peer exchange | An Iroh relay server, which `kimquy relay` runs ([running a relay](production.md#running-a-relay)). Forwards end-to-end encrypted traffic for nodes that cannot or choose not to connect directly. Sees the IP addresses of both ends, [their keys and traffic volume](#what-others-see), never the content |
| Bridge | Only by invitation | A relay reachable only through a [pluggable transport](#pluggable-transports), for readers on blocked networks, like Tor bridges. Holds no data |

## Relay-fronted storage nodes

A storage node is public by default: its address record carries its NodeID and direct addresses. An operator can set `network.address = "relay-only"` ([configuration](configuration.md#network)) to run the node relay-fronted, to keep a home address private, or to stop censors from listing storage node addresses from the DHT for IP blocking.

- The address record carries the NodeID and the URL of the node's home relay, never a direct address. An Iroh endpoint has one home relay at a time: of the relays in `network.relays`, the one it reaches with the lowest latency, and another one when that relay becomes unreachable, so listing several relays gives fallbacks.
- The node makes only outbound connections to its relay and never sets up a direct path: its Iroh endpoint has IP transports cleared (`clear_ip_transports`) and port mapping disabled, because any direct path or hole-punching attempt shows its address to the peer.
- The node connects to the relays in `network.relays` and to no other. Peers name their home relay in their address records, so a peer could name a relay of its own and learn the address of every node that calls it. Every relay connection of a relay-fronted node therefore goes through a CONNECT proxy on its loopback address, which opens tunnels to the named relays only; with a [pluggable transport](#pluggable-transports) the transport's proxy does the same. A peer whose home relay the operator did not name cannot be called, though it can call the node, so operators name the relays that the network's public nodes use. Such a holder fails no audit for it and stays in [placement](replication.md#placement), so relay-fronted and public nodes place shards alike.
- Every network operation goes through the relay: shard transfers, audits and all DHT messages. A DHT node sees the address of whoever sends it a request, so a relay-fronted node never talks to a DHT directly, and never announces content on external DHTs such as BitTorrent Mainline, whose provider records carry `IP:port`.
- [External sources](sources.md) that show the node's address are off: a BitTorrent swarm shows every peer, and an HTTP server sees its client. The node refuses a configuration that turns such a source on in this mode. The HTTP source is accepted when it goes through a proxy the operator names ([external sources](sources.md#configuration)).
- Relay operators may limit bandwidth per node.
- The node keeps every other obligation: it replicates only subscribed catalogs, honors tombstones and its blocklist, and answers audits.
- The relays in `network.relays` see the node's IP address, not its home relay alone: a peer is reached through the peer's own home relay, which may be any of them, so each of these relays may see whom the node calls. Operators choose relays they trust, preferably in another jurisdiction. A relay is a single hop, so this gives no anonymity against the relay or against an observer who sees both sides.

The test network (`scripts/testnet/run.py`, [development](development.md#test-network)) captures the packets of relay-fronted nodes while 20 nodes replicate, and one node joins through a relay of its own: relay-fronted nodes send packets to the relays they name and to no peer, DHT node or other relay. A local test (`crates/kimquy-net/tests/fetch.rs`) checks that a relay-only node binds no UDP socket, announces no IP address, and is reached by peers only through the relay, while a public node in the same setup gets a direct path. The mode is recommended to operators once a network across countries shows the same.

## Discovery

- Kademlia DHT whose messages travel over Iroh connections, on the protocol `kimquy/dht/1`. Iroh provides connections, relays and address lookup, but no content DHT. Buckets hold K = 20 contacts. A lookup follows 3 disjoint paths, as in S/Kademlia: each path keeps its own shortlist and asks one node at a time, sending its next request as soon as the last one ends, no node is asked by two paths, and the lookup ends when the 20 closest nodes of every path have answered. A request that gets no answer within 5 seconds, enough for one relay hop, fails, and the node that did not answer is left out of lookups for 10 minutes unless it sends a request first, so stopped nodes that others still list cost one timeout each. Nodes that answer only with each other's contacts can capture only the paths that reach them. Every request and answer carries the sender's signed address record, and a node adds a record to its table only when it belongs to the peer on the other end of the connection. A full bucket keeps its old contacts, which have proved to stay online, and keeps newcomers as replacements for contacts that stop answering.
- Three kinds of value: address records and holder records, each signed by the node key, and catalog heads:
  - **Address record:** `NodeID → home relay URL`, plus direct addresses for public nodes. On the public network a record leaves out the addresses of the node's local network, which reach nobody else and tell strangers about that network; `network.local_addresses` lists them. Nodes on one local network meet through a relay instead, tell each other these addresses over their encrypted connection and continue on a direct path. While no relay answers they cannot find each other, unless `network.local_addresses` is on. Iroh resolves node keys through Kimquy's DHT instead of its default DNS address lookup, so a node connects to a peer by its public key alone, and a node publishes its record again whenever its addresses change.
  - **Holder record:** `CatalogID → NodeID`, with the capacity the node gives that catalog and its declared country and network. One record per node per catalog; a node takes a record from its signer alone and keeps at most 256 per catalog. Of more, holders that give no space go first, then the latest comers of the IP range or relay that has the most, so many keys of one party push nobody else out. Which shards a holder keeps follows from [placement](replication.md#placement), so there is no record per file or per shard. Holder records never carry an IP address, so relay-fronted nodes can be holders.
  - **Catalog head:** `CatalogID → ` the genesis, resets, latest header and latest branch roots ([catalog head](catalogs.md#catalog-head)), at most 1 MiB. The network layer cannot judge a head, so a node checks and merges it through the catalog layer and refuses what does not verify.
- Records expire 24 hours after they were signed, and a record more than 10 minutes in the future is refused; nodes publish their records again before they expire. A node keeps at most 200,000 records and 256 MiB for others, of which one IP range may take 4,096 records and 32 MiB, and the nodes behind one relay 32,768 records and 128 MiB. When there is no room, the records farthest from the node go. A private network, where `network.local_addresses` is on, has no such parts. Records are deterministic CBOR signed with domain prefixes, covered by `tests/vectors/dht-v1.json`.
- Kimquy uses no n0.computer infrastructure: endpoints start from Iroh's minimal preset, which sets only the crypto provider (`ring`), with relays from Kimquy's own list and address lookup through its own DHT. Iroh's defaults rely on relays and a DNS server run by n0.computer, which would be a single point of failure.
- Sybil resistance following S/Kademlia: `NodeID = BLAKE3(public key)`, and every record carries a proof-of-work nonce for the key: `BLAKE3-derive-key("kimquy-dht-node-pow-v1", public key ‖ nonce)` must start with 20 zero bits, about a million hashes per identity.
- Per-bucket limits per IP range (/24 IPv4, /48 IPv6) against eclipse attacks, two contacts by default (`network.dht_per_range`). A node counts by the address its packets come from, and against the relay while they come through one, whatever address its record claims, so one relay cannot fill a bucket with the nodes behind it. On a private network, where `network.local_addresses` is on, the address in the record counts.

## Fetch protocol

Nodes move data with one Iroh protocol, `kimquy/fetch/2`. Each request opens its own QUIC stream and names one thing: an object by its BLAKE3 hash (catalog tree nodes, layout records), a shard by `(ContentID, group, index)`, what a node knows of a catalog's headers and branch roots by CatalogID, or which shards of a file it can serve by ContentID (`held`, answered with runs of groups of which it holds the same shards, so a node with the whole file answers in a few bytes). Objects and `held` answers come in parts of about 1 MiB, each a request of its own, so neither limits how long a file may be. The answer is a status byte (found, not found, error) followed by the bytes.

- The receiver checks everything: an object against its hash, a shard against its layout record, and catalog headers against the [owner chain](catalogs.md#key-rotation-and-recovery), so a peer cannot pass off wrong data.
- What a node serves is decided above the network layer: only content of the catalogs it subscribes to that its blocklists and license rules allow. A failure while reading reaches the peer as a generic error, without local details such as paths.
- Requests are deterministic CBOR, covered by `tests/vectors/fetch-v2.json`. A change to the wire format takes a new ALPN version.

## Bootstrap without a server

1. Seed list built into the program (`PUBLIC_SEEDS` and `PUBLIC_RELAYS` in `kimquy_net::bootstrap`), of nodes and relays run by independent operators. A seed is an invite string or a DNS name whose TXT records hold invite strings, one per record; a name lets its operator change the seeds without a release, and the built-in invites still work when the name does not resolve. Each invite is verified as any other, so a name's owner can list seeds but cannot forge them, and records that are not valid invites are skipped. A relay-only node looks up no name, since the DNS query shows its network that it runs Kimquy. `network.seeds` adds seeds, `network.relays` replaces the relays, and `network.public_network = false` leaves the built-in list out for a private network.
2. Peer exchange: every DHT message carries the sender's address record, which names its home relay, so nodes learn relays and peers from each other as they talk.
3. Invite strings: `kimquy1:` followed by the node's signed address record in unpadded base64url. The record carries the public key, proof of work, relay and direct addresses, so the receiver verifies it before use; transport parameters join it with [pluggable transports](#pluggable-transports). Similar to a WireGuard config or a Tor bridge line; shared by QR, message or file.
4. Peer cache from previous runs: up to 200 address records, newest first, tried before the seeds.

Any one working source is enough to join. A node waits up to 10 seconds for its home relay before it joins, so its address record and its invite name the relay. A node moves to another of its relays when that one becomes faster, so whoever calls it tries the relay its record names and every relay in their own `network.relays`; an invite works for as long as its node uses one of these. When no peer it knows answers, as after it started before its seeds or lost its connection, it asks its peer cache and seeds again in each upkeep round.

While it runs, a node repeats an upkeep round: it refreshes its DHT neighborhood and address record, syncs each subscribed catalog, publishes the head and a holder record of each catalog it gives space to, replicates and audits, drops expired DHT records and saves its peer cache. While a round takes longer than the time between rounds, as the first replication of a large catalog does, the node publishes its address, heads and holder records again at that interval, so it stays listed. A node that stops breaks off its round and goes on from what it holds at the next start. A catalog that fails to sync or publish is reported and retried in the next round without stopping the others.

## Wire layer

The Wire layer makes Kimquy traffic hard to identify and block. Iroh relay connections already run as HTTPS upgraded to WebSocket on TCP port 443, so on lightly filtered networks they look like ordinary web traffic. Where relays are blocked, Kimquy uses transports that already have reviewers and real users before it uses anything of its own.

### Pluggable transports

- The node runs existing pluggable transports as child processes over the standard pluggable transport protocol, as Arti does: obfs4 (`lyrebird`) and Snowflake. Their mature implementations are Go binaries; a Rust obfs4 crate exists but is still alpha.
- The node starts the transport program the operator installs (`network.transport_command`) as a managed client of version 1 of the pluggable transport protocol and reads the SOCKS5 address it reports. Iroh's relay client takes only an HTTP CONNECT proxy, so `kimquy-wire` runs one on the loopback address: each CONNECT to a relay becomes a SOCKS5 connection through the transport to the bridge in front of that relay, with the bridge's arguments as the SOCKS username and password. The proxy opens tunnels only to relays a bridge leads to, and TLS to the relay stays end to end through the tunnel.
- Snowflake accepts a connection at once and then looks for a volunteer to carry it, which may take longer than the 10 seconds Iroh gives a relay. When a bridge stays silent for 2 seconds, the proxy opens up to three spare connections and gives the oldest one to Iroh's next try, so the search goes on between tries. Spares close after a minute. In a test on one machine this carried a node over searches of up to 12 seconds; with 20 seconds it had not connected after a minute.
- Snowflake needs a network of its own for Kimquy: a broker, a server in front of a relay, and volunteers whose proxies accept that server. The proxies that volunteers run for Tor lead to Tor's servers alone. obfs4 needs one bridge, so it is the transport to start with.
- obfs4 makes traffic look random, and some filters block traffic for looking random. Snowflake looks like a video call.
- Bridges ([node roles](#node-roles)) are relays reachable only through a pluggable transport, and their addresses are shared only by invitation. `kimquy bridge` runs the server side: it starts the transport program as a managed server in front of a relay, which the operator runs or which belongs to someone else, and prints the bridge line for readers. The program forwards to that relay only, and the TLS between the reader's node and the relay passes through it unread. Its keys stay under `bridge/` in the store folder, so a restarted bridge keeps its line.

[Running a node](production.md#pluggable-transports-and-bridges) describes how an operator sets up transports and bridges.

### Custom Wire

Built only if measurements show that the pluggable transports above are blocked where Kimquy readers live. It keeps WireGuard's cryptographic core and removes every structured plaintext field, so packets look random from the first byte, or look like a real, common protocol. It needs an independent cryptographic audit before it is recommended to users.

#### Cryptographic core (no custom crypto)

- Each node adds an X25519 static key for Noise.
- Handshake: Noise `IK` (the initiator already knows the responder's static key), via the `snow` crate.
- Primitives: X25519, ChaCha20-Poly1305, BLAKE2s, HKDF, as in WireGuard.
- Replay protection with a TAI64N timestamp in the initiation, as in WireGuard.
- Stateless cookie DoS protection (MAC1/MAC2), as in WireGuard.
- Roaming: sessions are bound to keys, not IP addresses.

#### Removing WireGuard's fingerprints

| WireGuard trait | Kimquy Wire |
| --- | --- |
| Cleartext type byte plus three zero bytes | No cleartext header. Type and session index protected QUIC-style with a mask derived from the session key and a ciphertext sample |
| Ephemeral X25519 key sent in the clear | Encoded with Elligator2 so it is indistinguishable from random (regenerate when not representable, about half the time) |
| Fixed 148 / 92 byte handshakes | Random padding from a per-node distribution |
| Data packet sizes leak content | Bucketed padding; records may be merged or split |
| Session starts directly with a handshake | Optional junk packets before the handshake (like AmneziaWG's Jc) |
| Answers any structurally valid packet | Answers only when MAC1 is valid, which requires the node's static key; probers without it see silence |

#### Shells

- **Raw UDP:** fast, low overhead, fully random-looking. Weakness: "fully encrypted traffic" filters may block it for looking too random. For lightly filtered networks.
- **Mimic:** Wire runs inside a real QUIC/HTTP/3 or TLS 1.3 connection. REALITY-style: a probe without a valid key is forwarded to a real website. Higher overhead, blends with web traffic. The default shell on filtered networks.

Both share the Noise core and the inner record format; only the outer shell differs, so new shells (WebRTC, WebSocket) can be added without changing the core.

Remaining limit: timing and size analysis across a whole session can still reveal bulk transfers. Traffic shaping reduces this at a bandwidth cost.

## Sybil and poisoning resistance

Hashes and signatures already protect content, so fake nodes cannot alter data. What they can do is waste resources, hide honest nodes or publish junk catalogs.

| Attack | Symptom | Defense |
| --- | --- | --- |
| Fake shards | Node returns wrong data | Verify each shard against the layout record and each file against its ContentID; a holder that sends one shard or layout record that fails its hash loses standing with the receiving node for 24 hours, and an external source that sends bytes that fail the layout is skipped for that identifier for 24 hours |
| Fake storage | Node accepts shards but does not keep them | Sampled chunk audits against the layout record ([audits](replication.md#audits)); holders that fail lose standing and their shards stop counting toward durability targets |
| DHT Sybil | Thousands of fake nodes take over a DHT region | Proof-of-work NodeIDs, per-IP-range limits, disjoint-path lookups |
| Download flood | A peer fetches far more than it serves | Reading is open by design; `serve.reader_rate` and `serve.peer_rate` cap what non-holders get, and audited holders are served first ([serving limits](production.md#serving-limits)) |
| Protocol abuse | A peer floods a node with malformed messages or requests | The peer's key and its public address are banned for `serve.ban_time` ([serving limits](production.md#serving-limits)) |
| Eclipse | New node only meets attacker nodes | Bootstrap from independent sources; keep some long-lived peers pinned |
| Fake tombstones | A new catalog lists someone else's content and tombstones it | A tombstone affects only its own publisher's catalog; wider removal needs a blocklist feed the operator chose |
| Junk catalogs | New publisher floods millions of meaningless records | Nodes replicate only catalogs they explicitly subscribe to; no catalog is trusted automatically |
| Publisher impersonation | Forged catalog using a library's name | Identity is a CatalogID, not a name. Organizations publish their CatalogIDs on their official website or in DNS TXT |

Local reputation: each node keeps its own standing for each holder from what it observes itself: audits passed and failed, bytes that fail their hash, and how long the holder has passed its audits without losing standing. That span can only be earned by holding data through the node's own audits, so a new identity, or one created to shed a bad record, starts with none. A node keeps its standing of others in its store folder across restarts. The time it was away is taken from each span, because nobody audited then, and after more than a day away holders count again only once they pass another audit. There is no global score, because a global score is what a Sybil attacker wants to manipulate.

Signed ratings: a node that just joined knows nobody, so it may take the word of nodes its operator trusts, such as a few large libraries named by public key in `reputation.trusted`. A node signs the list of holders that pass its audits, each with since when, and gives it to peers that ask (`reputation.share`, on by default; [protocol](spec.md#ratings-kimquyratings1)). A signature shows who says it and not that it is true, so three rules keep fake nodes from gaining by praising each other:

- Ratings count only from the nodes the operator named. Nobody is trusted by default, and trust is not passed on to the nodes a trusted node trusts.
- They only lengthen the span of a holder that passes the node's own audits now. They never make a holder's shards count, change placement, or lift a lost standing.
- They name holders in good standing alone, since a list of bad ones would let a signer harm others.

Ratings name only holders of the catalogs the node gives space to, which it announces anyway. A node audits the holders of catalogs it only reads too, and naming those would tell which catalogs it reads, so a node that only reads shares no ratings.
