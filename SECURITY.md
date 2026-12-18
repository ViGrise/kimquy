# Security policy

## Supported versions

Kimquy has no release yet. Security fixes go to the `main` branch. Once releases exist, fixes are released for the latest minor version, and before 1.0 each minor release can contain incompatible changes.

| Version | Supported |
| --- | --- |
| `main` | Yes |

## Reporting a vulnerability

Report vulnerabilities privately through [GitHub private vulnerability reporting](https://github.com/ViGrise/kimquy/security/advisories/new). Do not open a public issue, pull request or discussion for a suspected vulnerability.

Include the affected commit, the configuration involved (with keys and secrets removed), steps to reproduce, and the impact you observed. A proof of concept helps. Limit it to what shows the issue.

You can expect an acknowledgement within 5 business days and a status update at least every 14 days until the report is resolved. Confirmed issues are fixed and disclosed through a GitHub security advisory. Unless the reporter asks otherwise, the advisory credits them.

## Scope

In scope:

- Acceptance of a shard, file, layout record or catalog that does not match its hash or signature
- Forgery of catalogs, tombstones or blocklist feeds, or a tombstone that removes content from a catalog other than its publisher's
- Exposure of the IP address of a node configured with `network.address = "relay-only"` to anyone other than its home relay, as described in the [network](docs/network.md#relay-fronted-storage-nodes)
- Audit responses that pass for a shard the holder cannot produce
- Replication of content from catalogs a node does not subscribe to, or of licenses its configuration excludes
- Memory safety, denial of service with small inputs, or resource exhaustion that bypasses configured quotas and limits

Out of scope:

- Behavior documented as intended. Examples include relays seeing the addresses of the nodes they serve, and a holder that rebuilds challenged chunks from other holders, as described in the [replication](docs/replication.md#audits)
- Vulnerabilities that need a compromised host, or a node, catalog owner, signer or recovery key
- Behavior of source plugins that an operator installs, except a plugin making the node accept data that fails verification
- Volumetric denial of service against a node
- Traffic analysis by a global passive observer

## Dependency advisories

CI and a daily scheduled job check the lockfile against the RustSec advisory database with `cargo deny`. Exceptions are recorded in `.config/deny.toml`.
