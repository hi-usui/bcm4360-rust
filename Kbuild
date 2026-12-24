# SPDX-License-Identifier: GPL-2.0
obj-m += bcm4360.o
# The crate is one object; rebuild it when any of its modules changes.
$(obj)/bcm4360.o: $(wildcard $(src)/hw/*.rs $(src)/hw/*/*.rs $(src)/linux/*.rs)
