#!/usr/bin/env bash
# Linux x86_64, release profile. See docs/architecture/budgets.md.
set -euo pipefail
export LC_ALL=C
binary=${1:?usage: check-cli-budget.sh path/to/khor-cli}
expected='Measure text @ demo-node/document → lines=1 chars=7 bytes=11'
max_bytes=1048576
max_rss_kib=8192
max_median_ms=200

bytes=$(stat -Lc %s "$binary")
samples=$(mktemp)
trap 'rm -f "$samples"' EXIT

# Warm the executable pages once. A wrong or hung result never counts as a fast run.
for run in 0 1 2 3 4 5; do
    actual=$(timeout -k 1s 5s /usr/bin/time -a -o "$samples" -f '%M %e' "$binary" demo 'Khor 中文')
    if [[ "$actual" != "$expected" ]]; then
        echo "Unexpected demo output on run $run: $actual" >&2
        exit 1
    fi
done

peak=$(awk '$1 > peak { peak=$1 } END { print peak+0 }' "$samples")
median=$(tail -n 5 "$samples" | sort -nk2 | awk 'NR == 3 { print int($2 * 1000 + 0.5) }')
echo "CLI release: ${bytes}/${max_bytes} bytes, peak RSS ${peak}/${max_rss_kib} KiB, warm median ${median}/${max_median_ms} ms"
if ! awk 'NF != 2 || $1 !~ /^[0-9]+$/ || $1 == 0 || $2 !~ /^[0-9]+[.][0-9]+$/ {exit 1} END {if (NR != 6) exit 1}' "$samples"; then
    echo 'Incomplete GNU time measurements' >&2
    exit 1
fi
if (( bytes > max_bytes || peak > max_rss_kib || median > max_median_ms )); then
    echo 'CLI budget exceeded. Check the dependency path and compare equivalent release builds.' >&2
    exit 1
fi
