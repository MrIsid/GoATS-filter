#!/usr/bin/env python3
"""Asks the official Minecraft server whether structures exist at predicted positions.

Usage: structure_probe.py SERVER_JAR CANDIDATES OUT_TSV [--label NAME] [--java JAVA] [--jobs N]

CANDIDATES holds "seed kind x z" lines as printed by
"cargo run --release --example structure_candidates -- VERSION SEED...". For every line the
script runs the game's "locate structure" command at that position and records whether the
nearest structure of that kind starts in the same chunk, and which variant the game reports.
"""
import argparse, collections, concurrent.futures, pathlib, shutil, tempfile

from server_probe import Server

# kind -> (dimension, locate argument)
KINDS = {
    "village": ("overworld", "#minecraft:village"),
    "desert_pyramid": ("overworld", "minecraft:desert_pyramid"),
    "jungle_pyramid": ("overworld", "minecraft:jungle_pyramid"),
    "shipwreck": ("overworld", "#minecraft:shipwreck"),
    "ruined_portal": ("overworld", "#minecraft:ruined_portal"),
    "buried_treasure": ("overworld", "minecraft:buried_treasure"),
    "bastion_remnant": ("the_nether", "minecraft:bastion_remnant"),
    "fortress": ("the_nether", "minecraft:fortress"),
}
ANSWER = r"The nearest (\S+)(?: \((\S+)\))? is at \[(-?\d+), ~, (-?\d+)\]|Could not find"


def probe(java, jar, seed, candidates, port):
    workdir = tempfile.mkdtemp(prefix="goats-probe-")
    server = Server(java, jar, seed, port, workdir)
    rows = []
    try:
        server.wait_for(r"Done \(")
        for kind, x, z in candidates:
            dimension, target = KINDS[kind]
            m = server.command(
                f"execute in minecraft:{dimension} positioned {x} 64 {z} run locate structure {target}", ANSWER, 600
            )
            present = bool(m.group(3)) and (int(m.group(3)) >> 4, int(m.group(4)) >> 4) == (x >> 4, z >> 4)
            variant = (m.group(2) or m.group(1)).replace("minecraft:", "") if present else ""
            rows.append((seed, kind, x, z, int(present), variant))
        return rows
    finally:
        server.stop()
        shutil.rmtree(workdir, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("server_jar")
    ap.add_argument("candidates")
    ap.add_argument("out_tsv")
    ap.add_argument("--label", help="version name written to the first column (default: jar file name)")
    ap.add_argument("--java", default="java")
    ap.add_argument("--jobs", type=int, default=2)
    args = ap.parse_args()

    jar = pathlib.Path(args.server_jar).resolve()
    label = args.label or jar.stem
    by_seed = collections.OrderedDict()
    for line in pathlib.Path(args.candidates).read_text().splitlines():
        seed, kind, x, z = line.split()
        by_seed.setdefault(int(seed), []).append((kind, int(x), int(z)))

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        futures = [pool.submit(probe, args.java, jar, s, c, 25600 + i) for i, (s, c) in enumerate(by_seed.items())]
        rows = [row for f in futures for row in f.result()]

    pathlib.Path(args.out_tsv).write_text("".join("\t".join(map(str, (label,) + r)) + "\n" for r in rows))
    print(f"{label}: {len(rows)} positions, {sum(r[4] for r in rows)} with a structure")


if __name__ == "__main__":
    main()
