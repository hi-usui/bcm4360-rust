#!/usr/bin/env python3
"""Add trace_printk register tracing to a b43-next tree's bcma-next PCI host.

Usage: instrument.py <b43-next-tree>
Every core register access is logged as
  "<op> <coreid> <bar0-offset> <value>"
and every window switch as "SW <coreid> <addr> <wrap>".
"""
import pathlib, re, sys
p = pathlib.Path(sys.argv[1]) / 'bcma-next/host_pci.c'
s = p.read_text()
def rd(width, ty):
    old = (f"static {ty} bcmn_host_pci_read{width}(struct bcmn_device *core, u16 offset)\n{{\n"
           f"\toffset += bcmn_host_pci_provide_access_to_core(core);\n"
           f"\treturn ioread{width}(core->bus->mmio + offset);\n}}")
    new = (f"static {ty} bcmn_host_pci_read{width}(struct bcmn_device *core, u16 offset)\n{{\n"
           f"\t{ty} v;\n\toffset += bcmn_host_pci_provide_access_to_core(core);\n"
           f"\tv = ioread{width}(core->bus->mmio + offset);\n"
           f"\ttrace_printk(\"R{width} %03x %04x %x\\n\", core->id.id, offset, v);\n\treturn v;\n}}")
    assert old in s, old
    return s.replace(old, new)
for w, t in ((8, 'u8'), (16, 'u16'), (32, 'u32')):
    s = rd(w, t)
for w in (8, 16, 32):
    pat = re.compile(r"(static void bcmn_host_pci_write%d\(struct bcmn_device \*core, u16 offset,\n\s+u%d value\)\n\{\n\toffset \+= bcmn_host_pci_provide_access_to_core\(core\);\n)" % (w, w))
    assert pat.search(s), w
    s = pat.sub(lambda m: m.group(1) + f"\ttrace_printk(\"W{w} %03x %04x %x\\n\", core->id.id, offset, value);\n", s)
old = "\treturn ioread32(core->bus->mmio + (1 * BCMN_CORE_SIZE) + offset);"
assert old in s
s = s.replace(old, "\t{ u32 v = ioread32(core->bus->mmio + (1 * BCMN_CORE_SIZE) + offset);\n"
              "\t  trace_printk(\"AR32 %03x %04x %x\\n\", core->id.id, offset, v); return v; }")
old = "\tiowrite32(value, core->bus->mmio + (1 * BCMN_CORE_SIZE) + offset);"
assert old in s
s = s.replace(old, "\ttrace_printk(\"AW32 %03x %04x %x\\n\", core->id.id, offset, value);\n" + old)
old = "\tcore->bus->mapped_core = core;\n"
assert old in s
s = s.replace(old, old + "\ttrace_printk(\"SW %03x %08x %08x\\n\", core->id.id, core->addr, core->wrap);\n", 1)
# block I/O: log the call (data volume is large; count only)
s = s.replace("\tvoid __iomem *addr = core->bus->mmio + offset;\n\tif (core->bus->mapped_core != core)\n\t\tbcmn_host_pci_switch_core(core);\n\tswitch (reg_width) {\n\tcase sizeof(u8):\n\t\tioread8_rep",
              "\tvoid __iomem *addr = core->bus->mmio + offset;\n\tif (core->bus->mapped_core != core)\n\t\tbcmn_host_pci_switch_core(core);\n\ttrace_printk(\"BR %03x %04x n=%zu w=%u\\n\", core->id.id, offset, count, reg_width);\n\tswitch (reg_width) {\n\tcase sizeof(u8):\n\t\tioread8_rep")
s = s.replace("\tvoid __iomem *addr = core->bus->mmio + offset;\n\tif (core->bus->mapped_core != core)\n\t\tbcmn_host_pci_switch_core(core);\n\tswitch (reg_width) {\n\tcase sizeof(u8):\n\t\tiowrite8_rep",
              "\tvoid __iomem *addr = core->bus->mmio + offset;\n\tif (core->bus->mapped_core != core)\n\t\tbcmn_host_pci_switch_core(core);\n\ttrace_printk(\"BW %03x %04x n=%zu w=%u\\n\", core->id.id, offset, count, reg_width);\n\tswitch (reg_width) {\n\tcase sizeof(u8):\n\t\tiowrite8_rep")
p.write_text(s)
print('instrumented', p)
