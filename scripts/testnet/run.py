#!/usr/bin/env python3
"""Runs the test network: relays, 20 nodes in five delayed regions, and a reader.

Each machine is a container with an address of its own. The run publishes
files, waits until they are spread, reads them back, checks that nodes behind
relays sent packets to relays alone, stops 30% of the nodes at once, the
publisher among them, waits for the network to heal, and removes a file.
Needs Docker and nothing else. Exits with 1 when a check fails.
"""

import argparse
import hashlib
import os
import random
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
IMAGE = "kimquy-testnet"
NETWORK = "kimquy-testnet"
LABEL = "kimquy-testnet"
SUBNET = "10.77.0.0/16"
# One-way delay of what each region sends, in milliseconds.
REGIONS = [5, 25, 50, 80, 120]
NODES = 20
# Every fourth node reaches the others through relays alone.
HIDDEN = [n for n in range(NODES) if n % 4 == 3]
RELAYS = {"relay-1": "10.77.200.1", "relay-2": "10.77.201.1"}
RELAY_PORT = 3340
# A relay that no operator of a hidden node chose. A node of its owner joins the
# network through it, so peers that contact the node learn its URL.
ROGUE_RELAY = "10.77.202.1"
STOPPED = 6
# The machines after the nodes: one that only reads, and the rogue relay's node.
READER, ROGUE = NODES, NODES + 1
CODING = "4+8"
# Far above the default of 20, so stopped nodes are noticed in minutes.
AUDITS_PER_DAY = "100000"
CAPTURE = "/kimquy/packets.pcap"
MIB = 1 << 20

started = time.time()
failures = []


def say(text):
    print(f"[{time.time() - started:6.0f}s] {text}", flush=True)


def check(passed, text):
    say(f"{'ok  ' if passed else 'FAIL'}  {text}")
    if not passed:
        failures.append(text)


def docker(*args, text=None, fail=True):
    done = subprocess.run(["docker", *args], input=text, capture_output=True, text=True)
    if fail and done.returncode != 0:
        raise RuntimeError(f"docker {' '.join(args[:4])}: {done.stderr.strip()}")
    return done


def kimquy(name, *args, fail=True):
    return docker("exec", name, "kimquy", *args, fail=fail)


def node_name(n):
    return f"node-{n + 1:02}"


def address(n):
    return f"10.77.{n % len(REGIONS) + 1}.{n + 10}"


def wait_for(what, seconds, ready, pause=2):
    """Polls `ready` until it returns something true, and returns that."""
    end = time.time() + seconds
    while time.time() < end:
        result = ready()
        if result:
            return result
        time.sleep(pause)
    check(False, f"{what} within {seconds} seconds")
    return None


def machine(name, ip, delay, *command, config=None, capture=False):
    options = ["--label", LABEL, "--network", NETWORK, "--ip", ip, "--cap-add", "NET_ADMIN"]
    options += ["-e", f"DELAY_MS={delay}"]
    if capture:
        options += ["-e", f"CAPTURE={CAPTURE}"]
    docker("create", "--init", "--name", name, *options, IMAGE, "machine", *command)
    if config is not None:
        write(name, "/kimquy/kimquy.toml", config.encode())
    docker("start", name)


def write(name, path, data):
    """Writes a file into a container, running or not."""
    import io
    import tarfile

    held = io.BytesIO()
    with tarfile.open(fileobj=held, mode="w") as tar:
        entry = tarfile.TarInfo(os.path.basename(path))
        entry.size = len(data)
        tar.addfile(entry, io.BytesIO(data))
    subprocess.run(
        ["docker", "cp", "-", f"{name}:{os.path.dirname(path)}"],
        input=held.getvalue(),
        check=True,
        capture_output=True,
    )


def config(n, seeds, catalog, quota, through=tuple(RELAYS.values())):
    relays = ", ".join(f'"http://{ip}:{RELAY_PORT}"' for ip in through)
    lines = ["[network]", "public_network = false", f"relays = [{relays}]"]
    if n in HIDDEN:
        lines.append('address = "relay-only"')
    else:
        lines.append(f'bind = "{address(n)}:4433"')
    lines.append("seeds = [" + ", ".join(f'"{seed}"' for seed in seeds) + "]")
    # The network has no way to the Internet's sources.
    lines += ["", "[sources]", "http.enabled = false", "iroh-blobs.enabled = false"]
    if catalog:
        lines += ["", f'[catalog."{catalog}"]', f'storage.quota = "{quota}"', "updates.lock = false"]
    return "\n".join(lines) + "\n"


def start_node(n, seeds, catalog, quota="1 GiB", interval=10, **options):
    machine(
        node_name(n),
        address(n),
        REGIONS[n % len(REGIONS)],
        "kimquy",
        "run",
        "--interval",
        str(interval),
        config=config(n, seeds, catalog, quota, **options),
        capture=n in HIDDEN,
    )


def invite(name):
    found = re.search(r"^invite (\S+)", docker("logs", name).stdout, re.M)
    return found and found.group(1)


def status(name, catalog):
    done = kimquy(name, "catalog", "status", catalog, fail=False)
    counts = re.search(
        r"files: (\d+), below target: (\d+), layout unknown: (\d+)", done.stdout
    )
    if not counts:
        return None
    holders = re.findall(r"^  ([0-9a-f]{64})  .*$", done.stdout, re.M)
    proven = len(re.findall(r"  proven", done.stdout))
    lost = len(re.findall(r"  lost", done.stdout))
    files, below, unknown = map(int, counts.groups())
    return {
        "holders": len(holders),
        "proven": proven,
        "lost": lost,
        "files": files,
        "below": below + unknown,
        "text": done.stdout,
    }


def spread(name, catalog, holders):
    """Whether `name` counts every holder and every file reaches its target."""
    now = status(name, catalog)
    if now is None:
        return None
    say(f"      {name}: {now['proven']} holders proven, {now['lost']} lost, {now['below']} of {now['files']} files below target")
    return now if now["proven"] >= holders - 1 and now["below"] == 0 and now["files"] else None


def read_all(name, files):
    """Reads every file on `name` and compares it byte for byte."""

    def read(item):
        path, (content, digest) = item
        out = f"/kimquy/read-{random.getrandbits(64):x}"
        begun = time.time()
        done = kimquy(name, "get", content, "--out", out, fail=False)
        if done.returncode != 0:
            return f"{path}: {done.stderr.strip()}", 0
        got = docker("exec", name, "sh", "-c", f"sha256sum {out} && rm {out}").stdout.split()[0]
        return (None if got == digest else f"{path}: other bytes"), time.time() - begun

    results = [read(item) for item in files.items()]
    wrong = [problem for problem, _ in results if problem]
    return wrong, max(took for _, took in results)


def packets(n):
    """Packets node `n` sent, counted by the address they went to."""
    own = address(n)
    done = docker(
        "exec", node_name(n), "tcpdump", "-n", "-q", "-t", "-r", CAPTURE, "ip", "and", "src", "host", own,
        fail=False,
    )
    counts = {}
    for line in done.stdout.splitlines():
        found = re.match(r"IP \S+ > (\d+\.\d+\.\d+\.\d+)", line)
        if found:
            counts[found.group(1)] = counts.get(found.group(1), 0) + 1
    return counts


def samples():
    """Files of several kinds: noise that does not compress, and text."""
    chance = random.Random(20)
    files = {}
    for size in [17, 70_000, 3 * MIB, 9 * MIB + 1]:
        files[f"noise/{size}.bin"] = chance.randbytes(size)
    for lines in [1, 4_000, 400_000, 1_200_000]:
        text = "".join(f"{n} {chance.random()} trăm năm trong cõi người ta\n" for n in range(lines))
        files[f"text/{lines}.txt"] = text.encode()
    return files


def clean():
    names = docker("ps", "-aq", "--filter", f"label={LABEL}").stdout.split()
    if names:
        docker("rm", "-f", "-v", *names)
    docker("network", "rm", NETWORK, fail=False)


def build():
    lock = (ROOT / "Cargo.lock").read_text()
    iroh = re.search(r'name = "iroh"\nversion = "([^"]+)"', lock).group(1)
    say("building the image")
    subprocess.run(
        ["docker", "build", "-q", "--build-arg", f"IROH_VERSION={iroh}"]
        + ["-f", str(ROOT / "scripts/testnet/Dockerfile"), "-t", IMAGE, str(ROOT)],
        check=True,
        stdout=subprocess.DEVNULL,
    )


def run():
    clean()
    docker("network", "create", "--subnet", SUBNET, "--internal", NETWORK)
    for name, ip in [*RELAYS.items(), ("rogue-relay", ROGUE_RELAY)]:
        machine(name, ip, 20, "iroh-relay", "--dev")

    start_node(0, [], None)
    first = wait_for("the first node starts", 60, lambda: invite(node_name(0)), 0.5)
    publisher = node_name(0)
    catalog = kimquy(
        publisher, "catalog", "create", "--name", "Thư viện", "--contact", "takedown@example.org",
        "--recovery-key-out", "/kimquy/recovery.key", "--coding", CODING,
        "--audits-per-day", AUDITS_PER_DAY,
    ).stdout.strip()
    # The publisher gives its own catalog space too, so it counts as a holder.
    write(publisher, "/kimquy/kimquy.toml", config(0, [], catalog, "1 GiB").encode())
    docker("restart", publisher)
    files = {}
    wait_for("the publisher starts", 60, lambda: kimquy(publisher, "catalog", "list", fail=False).returncode == 0)
    for path, data in samples().items():
        write(publisher, "/kimquy/source", data)
        content = kimquy(
            publisher, "publish", "/kimquy/source", "--catalog", catalog, "--license", "CC0-1.0",
            "--path", path, "--title", path,
        ).stdout.strip()
        files[path] = (content, hashlib.sha256(data).hexdigest())
    say(f"published {len(files)} files with coding {CODING}")

    start_node(ROGUE, [first], catalog, through=[ROGUE_RELAY])
    with ThreadPoolExecutor(5) as pool:
        list(pool.map(lambda n: start_node(n, [first], catalog), range(1, NODES)))
    say(f"started {NODES} nodes, {len(HIDDEN)} of them behind relays")
    begun = time.time()
    spread_out = wait_for(
        "the files are spread", 900, lambda: spread(publisher, catalog, NODES), 10
    )
    if spread_out:
        check(True, f"all {NODES} nodes hold the catalog, in {time.time() - begun:.0f} seconds")
    else:
        print((status(publisher, catalog) or {}).get("text", ""))

    for n in HIDDEN:
        # The rogue relay's node is listed and cannot be called, so it is not proven.
        seen = wait_for(
            f"{node_name(n)} audits every node",
            180,
            lambda: (now := status(node_name(n), catalog)) and now["proven"] >= NODES and now,
            5,
        )
        check(bool(seen) and seen["lost"] == 0, f"{node_name(n)}, behind relays, counts every node")

    start_node(READER, [first], catalog, quota="0")
    name = node_name(READER)
    wait_for(
        "the reader syncs the catalog",
        120,
        lambda: kimquy(name, "catalog", "files", catalog, fail=False).stdout.count("\n") == len(files),
    )
    wrong, slowest = read_all(name, files)
    check(not wrong, f"a reader gets every file, the slowest in {slowest:.1f} seconds {wrong or ''}")

    for n in HIDDEN:
        counts = packets(n)
        direct = {ip: count for ip, count in counts.items() if ip not in RELAYS.values()}
        sent = ", ".join(f"{relay}: {counts.get(ip, 0)}" for relay, ip in RELAYS.items())
        check(
            counts and not direct,
            f"{node_name(n)} sent packets to relays alone ({sent}) {direct or ''}",
        )

    others = [n for n in range(1, NODES)]
    random.Random(int(os.environ.get("SEED", "1"))).shuffle(others)
    stopped = [0] + others[: STOPPED - 1]
    alive = others[STOPPED - 1 :]
    docker("kill", *[node_name(n) for n in stopped])
    say("stopped " + ", ".join(node_name(n) for n in stopped))
    wrong, slowest = read_all(name, files)
    check(not wrong, f"every file reads back right after, the slowest in {slowest:.1f} seconds {wrong or ''}")

    begun = time.time()
    witness = node_name(alive[0])
    healed = wait_for(
        "the network heals", 1200, lambda: spread(witness, catalog, len(alive)), 10
    )
    if healed:
        check(True, f"every file is back at its target, in {time.time() - begun:.0f} seconds")
        wrong, _ = read_all(name, files)
        check(not wrong, f"every file reads back after healing {wrong or ''}")
    else:
        print((status(witness, catalog) or {}).get("text", ""))

    docker("start", publisher)
    wait_for("the publisher returns", 60, lambda: kimquy(publisher, "catalog", "list", fail=False).returncode == 0)
    path, (content, _) = next(iter(files.items()))
    kimquy(publisher, "unpublish", content, "--catalog", catalog, "--reason", "copyright")

    def removed():
        left = [
            n for n in alive
            if re.search(
                rf"  {re.escape(path)}  ",
                kimquy(node_name(n), "store", "ls", "--catalog", catalog, fail=False).stdout,
            )
        ]
        return not left

    if wait_for("a tombstone reaches every node", 300, removed, 5):
        check(True, "a removed file left every node")
    gone = kimquy(name, "get", content, "--out", "/kimquy/gone", fail=False)
    check(gone.returncode != 0, "the removed file cannot be read")


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--no-build", action="store_true", help="use the image of an earlier run")
    options.add_argument("--keep", action="store_true", help="leave the machines running")
    chosen = options.parse_args()
    if not chosen.no_build:
        build()
    try:
        run()
    finally:
        if not chosen.keep:
            clean()
    if failures:
        sys.exit(f"{len(failures)} checks failed")
    say("every check passed")


if __name__ == "__main__":
    main()
