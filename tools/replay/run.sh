#!/bin/sh
# Replays the recorded b43-next trace against the hardware layer.
# usage: tools/replay/run.sh [last-call]
# B43_FW_DIR: the b43 firmware directory (default: firmware/b43).
# The trace (traces/b43-next-2g-assoc.ops.zst) is b43-next's register
# accesses from insmod through a 2.4 GHz association, captured with
# tools/b43-trace/capture.sh and converted with tools/trace_ops.py.
#
# By default the replay stops at call 36. Call 37, the scan's first channel
# switch, writes CRS thresholds derived from noise samples that b43-next
# took in its interrupt thread. The replay does not emulate interrupts yet,
# so that state differs from here on.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# The firmware the driver uploads, the repository's by default.
B43_FW_DIR=$(cd "${B43_FW_DIR:-$here/../../firmware/b43}" && pwd)
export B43_FW_DIR
cd "$here"
cargo build --release -q
ops=target/b43-next-2g-assoc.ops
# Extracted again whenever the trace is newer than the copy.
[ "$ops" -nt traces/b43-next-2g-assoc.ops.zst ] || zstd -q -f -d traces/b43-next-2g-assoc.ops.zst -o "$ops"
exec target/release/replay "$ops" "${1:-36}"
