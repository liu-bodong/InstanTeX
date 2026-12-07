#!/bin/sh
# Checks `instantex --serve` (see serve.py) with a temporary cache.
here=$(cd "$(dirname "$0")" && pwd)
bin=${INSTANTEX:-$here/../../target/release/instantex}
work=$(mktemp -d)
export INSTANTEX_CACHE="$work/cache"
python3 "$here/serve.py" "$bin" "$work" && rm -rf "$work"
