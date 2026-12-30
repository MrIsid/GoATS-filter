#!/bin/sh
# Usage: tools/mc-reference/test.sh VERSION SEEDINFO   (run inside a scratch directory)
# Generates the chunks listed in SEEDINFO with the official server of VERSION and prints
# the buried treasure chests it finds. Needs the Java version that release requires.
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
SEEDINFO=$(realpath "$2")
[ -f manifest.json ] || curl -sSo manifest.json https://piston-meta.mojang.com/mc/game/version_manifest_v2.json
cp "$HERE"/*.py "$HERE"/Run.template .
mkdir -p check && javac -d . "$HERE/Loader.java"
python3 fetch_version.py "$1"
python3 gen.py "$1"
cd "$1"
java -Xmx4g -cp '..:*' check.Loader < "$SEEDINFO" > test.log 2>&1 || { tail -40 test.log; exit 1; }
grep -E '^(RESULT|MISSING|LOOT|END)' test.log
