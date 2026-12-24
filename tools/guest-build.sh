#!/bin/sh
# Copies this tree to a test machine's ~/bcm4360 over ssh and builds
# bcm4360.ko there.
# usage: tools/guest-build.sh
# The machine is reached with $BCM4360_SSH (default: ssh bcm4360-archlinux).
set -eu
src=$(cd "$(dirname "$0")/.." && pwd)
ssh=${BCM4360_SSH:-ssh bcm4360-archlinux}
# Without rsync there: replace the sources, keep the build outputs.
(cd "$src" && COPYFILE_DISABLE=1 tar -czf - --exclude .git --exclude docs \
	--exclude tools/replay/target --exclude tools/replay/traces \
	--exclude linux/kbindings.rs --exclude '*.o' --exclude '*.ko' --exclude '.*.cmd' .) |
	$ssh 'mkdir -p ~/bcm4360 && cd ~/bcm4360 && rm -rf hw linux tools && tar -xzf - 2>/dev/null'
$ssh 'cd ~/bcm4360 && rm -f bcm4360.ko && make 2>&1 | grep -E "^(warning|error)" -A8; test -f bcm4360.ko && sha256sum bcm4360.ko'
