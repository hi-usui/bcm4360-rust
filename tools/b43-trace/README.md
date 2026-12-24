# b43-next register trace

These tools record every register access b43-next makes on the BCM4360, as
used to verify the Rust driver (`tools/replay`).

1. `instrument.py <b43-next tree>` adds a `trace_printk` to each register
   accessor of bcma-next's PCI host (`bcma-next/host_pci.c`). Build the tree
   on the test machine as usual.
2. `sudo capture.sh <instrumented b43-next.ko> <outdir>` traces with the
   ftrace `function` tracer, from `insmod` through a 2.4 GHz association
   (the NetworkManager profile `Lumiere-2g`, a 2.4 GHz copy of `Lumiere`:
   edit the script for another network) and a gateway ping. It leaves `trace.txt`, `dmesg.txt`,
   `ping.txt` and the per-CPU `stats.txt` in `<outdir>`.
   - The function events give each access its C function. The hot accessors
     are excluded with `:mod:b43_next` notrace entries.
   - The buffer must not overflow: `grep -c LOST trace.txt` must print 0.
   - The script turns auto-connect off for `Lumiere`.
3. `tools/trace_ops.py trace.txt ops.txt` turns the capture into the op
   stream the replay reads. Each top-level call, per task, starts a
   `== function <- caller` segment.

The capture of 2026-12-22 (2.26 million accesses, no losses) is
`tools/replay/traces/b43-next-2g-assoc.ops.zst`. In it, the card's and the
AP's MAC addresses are replaced by documentation addresses (RFC 7042:
00:00:5e:00:53:01 and :02), and the SPROM's CRC is recomputed to match.
