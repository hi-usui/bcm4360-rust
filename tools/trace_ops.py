#!/usr/bin/env python3
"""Convert an ftrace capture of an instrumented b43-next into an op stream.

Input: the `trace` file written by tools/b43-trace/capture.sh.
Output lines (one per register access, in timestamp order):
    <seq> <pid> <ctx> <op> <core> <offset> <value> <function>
where ctx is 'h' for hard-IRQ context and '-' otherwise, offsets are
core-relative (fixed ChipCommon window removed) and function is the most
recent traced b43-next function on that pid. Each op belongs to the latest
top-level (externally called) b43-next function of its own pid; a header
    == <function> <- <caller> pid=<pid>
precedes the first op of every such call. Markers are kept as "== MARK x".
"""
import re, sys
LINE = re.compile(r'^\s*(.+?)-(\d+)\s+\[(\d+)\]\s+(\S+)\s+([\d.]+):\s+(\S+?):?\s+(.*)$')
INTERNAL = ('b43', 'bcmn', 'op64', 'dma_', 'setup_rx', 'actab', 'r2069', 'rxiqcal',
            'do_key', 'keymac', 'parse_cookie', 'unmap_tx', 'rx_tkip')
FIXED = {0x800: 0x3000}
def main(src, dst):
    last = {}
    top = {}
    current = None
    seq = 0
    with open(src, errors='replace') as f, open(dst, 'w') as out:
        for line in f:
            m = LINE.match(line)
            if not m:
                continue
            task, pid, cpu, flags, ts, ev, rest = m.groups()
            if ev == 'tracing_mark_write':
                out.write(f'== {rest.strip()}\n')
                continue
            if ev.startswith('bcmn_host_pci_') and not rest.startswith('<-'):
                parts = rest.split()
                op = parts[0]
                if op == 'SW':
                    continue
                core = int(parts[1], 16)
                off = int(parts[2], 16) - FIXED.get(core, 0) if op[0] in 'RW' else int(parts[2], 16)
                val = int(parts[3], 16)
                ctx = 'h' if 'h' in flags[1:4] else '-'
                seg = (pid, top.get(pid, '?'))
                if ctx == '-' and seg != current:
                    out.write(f'== {seg[1]} pid={pid}\n')
                    current = seg
                out.write(f'{seq} {pid} {ctx} {op} {core:03x} {off:04x} {val:x} {last.get(pid, "?")}\n')
                seq += 1
                continue
            mm = re.match(r'<-(\S+)', rest)
            if mm:
                parent = mm.group(1)
                last[pid] = ev
                if not parent.startswith(INTERNAL) and 'h' not in flags[1:4]:
                    top[pid] = f'{ev} <- {parent}#{seq}'
if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2])
