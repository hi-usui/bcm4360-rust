# SPDX-License-Identifier: GPL-2.0
KVER ?= $(shell uname -r)
KDIR ?= /lib/modules/$(KVER)/build
MODDIR := $(DESTDIR)/lib/modules/$(KVER)/extra
FWDIR := $(DESTDIR)/lib/firmware/b43
FIRMWARE := firmware/b43/ucode42.fw firmware/b43/ac1initvals42.fw firmware/b43/ac1bsinitvals42.fw
# Optional: wake on WLAN in suspend to RAM (make wake-firmware).
WAKE_FIRMWARE := $(addprefix firmware/b43/,ucode42_wowl.fw ucode42_aeswake.fw wakeac1initvals42.fw wakeac1bsinitvals42.fw)

all: rustc-check linux/kbindings.rs
	$(MAKE) -C $(KDIR) M=$(CURDIR) modules

# A Rust module builds only with the rustc its kernel was built with.
rustc-check:
	@test -f $(KDIR)/.config || { echo "No kernel build tree at $(KDIR): install the kernel headers"; exit 1; }
	@grep -q '^CONFIG_RUST=y' $(KDIR)/.config || { echo "The kernel at $(KDIR) is built without Rust support (CONFIG_RUST)"; exit 1; }
	@want=$$(sed -n 's/^CONFIG_RUSTC_VERSION_TEXT="\(.*\)"/\1/p' $(KDIR)/.config); \
	have=$$(rustc --version 2>/dev/null); \
	[ "$$want" = "$$have" ] || { echo "The kernel was built with '$$want', but rustc is '$$have'"; exit 1; }

linux/kbindings.rs: linux/kbindings.h linux/gen_bindings.sh
	KDIR=$(KDIR) linux/gen_bindings.sh $@

# The module, the firmware, and the blacklist that leaves the BCM4360 to
# bcm4360. A different firmware file already installed is kept as <file>.~N~.
install:
	@test -f bcm4360.ko || { echo "bcm4360.ko is not built: run make first"; exit 1; }
	install -Dm644 bcm4360.ko $(MODDIR)/bcm4360.ko
	install -Dm644 -C --backup=numbered -t $(FWDIR) $(FIRMWARE)
	if [ -f firmware/b43/ucode42_wowl.fw ]; then install -Dm644 -C -t $(FWDIR) $(WAKE_FIRMWARE); fi
	install -Dm644 etc/modprobe.d/bcm4360.conf $(DESTDIR)/etc/modprobe.d/bcm4360.conf
	[ -n "$(DESTDIR)" ] || depmod -a $(KVER)

# Broadcom's wake-on-WLAN microcode, from its Windows driver: downloaded,
# or DRIVER=<the .cab or bcmwl63a.sys>. Not in the repository.
wake-firmware:
	tools/wake-firmware.py $(DRIVER)

# The firmware stays: other b43 drivers use it.
uninstall:
	rm -f $(MODDIR)/bcm4360.ko $(DESTDIR)/etc/modprobe.d/bcm4360.conf
	[ -n "$(DESTDIR)" ] || depmod -a $(KVER)

clean:
	$(MAKE) -C $(KDIR) M=$(CURDIR) clean
	rm -f linux/kbindings.rs

.PHONY: all rustc-check wake-firmware install uninstall clean
