#!/usr/bin/env python3
"""Records the world spawn and the stronghold nearest to the origin from the official server.

Usage: world_probe.py SERVER_JAR OUT_TSV SEED... [--label NAME] [--java JAVA] [--jobs N]

Writes "version seed spawn x z" and "version seed stronghold x z" rows. The spawn is read from
the level.dat the server saves; the stronghold comes from "locate structure" at 0, 0.
"""
import argparse, concurrent.futures, gzip, pathlib, re, shutil, struct, tempfile

from server_probe import Server

STRONGHOLD = r"The nearest \S+(?: \(\S+\))? is at \[(-?\d+), ~, (-?\d+)\]|Could not find"


def read_spawn(workdir):
    raw = gzip.open(next(pathlib.Path(workdir).rglob("level.dat"))).read()
    x, z = raw.find(b"\x03\x00\x06SpawnX"), raw.find(b"\x03\x00\x06SpawnZ")
    if x >= 0 and z >= 0:  # up to 1.21.x: two int tags
        return struct.unpack(">i", raw[x + 9 : x + 13])[0], struct.unpack(">i", raw[z + 9 : z + 13])[0]
    m = re.search(rb"\x0a\x00\x05spawn.*?\x0b\x00\x03pos\x00\x00\x00\x03(.{12})", raw, re.S)  # 26.x: spawn.pos int array
    sx, _, sz = struct.unpack(">iii", m.group(1))
    return sx, sz


def probe(java, jar, seed, port):
    workdir = tempfile.mkdtemp(prefix="goats-probe-")
    server = Server(java, jar, seed, port, workdir)
    try:
        server.wait_for(r"Done \(")
        m = server.command("execute positioned 0 64 0 run locate structure minecraft:stronghold", STRONGHOLD, 600)
        server.command("save-all flush", r"Saved the game", 300)
        rows = [(seed, "spawn") + read_spawn(workdir)]
        if m.group(1):
            rows.append((seed, "stronghold", int(m.group(1)), int(m.group(2))))
        return rows
    finally:
        server.stop()
        shutil.rmtree(workdir, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("server_jar")
    ap.add_argument("out_tsv")
    ap.add_argument("seeds", nargs="+", type=int)
    ap.add_argument("--label", help="version name written to the first column (default: jar file name)")
    ap.add_argument("--java", default="java")
    ap.add_argument("--jobs", type=int, default=2)
    args = ap.parse_args()

    jar = pathlib.Path(args.server_jar).resolve()
    label = args.label or jar.stem
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        futures = [pool.submit(probe, args.java, jar, s, 25700 + i) for i, s in enumerate(args.seeds)]
        rows = [row for f in futures for row in f.result()]
    pathlib.Path(args.out_tsv).write_text("".join("\t".join(map(str, (label,) + r)) + "\n" for r in rows))
    print(f"{label}: {len(rows)} rows")


if __name__ == "__main__":
    main()
