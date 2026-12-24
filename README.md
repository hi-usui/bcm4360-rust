# BCM4360 Rust driver

A Linux kernel driver for the Broadcom BCM4360 802.11ac chip (BCM94360NG,
PCI `14e4:43a0`), written in Rust. It is a port of the open-source b43-next
C driver and its bcma-next bus driver, reduced to the code this card runs.
This repository's history before the commit "Rust driver for BCM94360NG" is
b43-next's; the port follows b43-next at commit `0e8094582aef`.

## Status

The driver works as a Wi-Fi station on 2.4 and 5 GHz in an Arch Linux VM
the card is passed through to, with nothing but `bcm4360.ko` bound to the
card. It passes the same 35-test network suite as b43-next on both bands
([tools/nettest/](tools/nettest/), 2026-12-22):

| | Rust, 5 GHz | b43-next, 5 GHz | Rust, 2.4 GHz | b43-next, 2.4 GHz |
| --- | --- | --- | --- | --- |
| Link | VHT80, 2 streams | VHT80, 2 streams | HT20, 2 streams | HT20, 2 streams |
| Tests passed | 35/35 | 35/35 | 35/35 | 35/35 (soak re-run) |
| TCP down / up, Mbit/s | 212 / 252 | 211 / 288 | 27 / 34 | 28 / 27 |
| Internet down / up, Mbit/s | 196 / 158 | 188 / 200 | 27 / 26 | 26 / 36 |
| 5-minute soak, TCP | 213 Mbit/s | 207 Mbit/s | 25 Mbit/s | 26 Mbit/s |

The full comparison, test by test, is
[docs/test-results-2026-12-22.md](docs/test-results-2026-12-22.md). The
internet figures vary with the ISP from run to run. Installed with
`make install` from a fresh clone, it took the card from b43-next at boot
and passed the suite again on 5 GHz.

What it does:
- Probes the BCMA bus, boots the 784.2 microcode, brings up the AC-PHY and
  radio 2069 and calibrates, on both bands, on 20, 40 and 80 MHz channels.
  The AP's 2.4 GHz BSS runs at 20 MHz (its 20/40 MHz coexistence check
  falls back because of overlapping neighbours), so 40 MHz was tested on
  5 GHz with VHT turned off in the station: HT40 on channels 36+40, TCP
  102 / 99 Mbit/s, as b43-next's 105 / 103
  ([docs/ht40-and-two-stream-2026-12-22.md](docs/ht40-and-two-stream-2026-12-22.md)).
- HT and VHT rates both ways (MCS 0-15, VHT-MCS 0-9 on two streams), with
  rate control fallbacks in the TX header. Two-stream transmission above
  MCS 3 mostly fails here with both drivers, so rate control sends one
  stream at high MCS; reception uses both streams.
- A-MPDUs: block ack sessions both ways. The microcode aggregates; the
  driver resends MPDUs a block ack missed and sends BlockAckReqs for lost
  ones. Received A-MSDUs are put back together from their pieces.
- Hardware CCMP (WEP keys go to the hardware too, untested; TKIP and the
  other ciphers stay with mac80211). Group keys in hardware are what lets
  the microcode pass protected multicast and broadcast frames (IPv6
  neighbour discovery, ARP).
- WPA2-PSK with NetworkManager, DHCP and SLAAC, scanning during traffic,
  reconnects, and unloading and reloading while associated.
- Recovery: when a transmit queue stalls (frames on a DMA ring and no
  status for 3 s), the microcode panics or a DMA error occurs, the driver
  stops the device and mac80211 restarts it, association and keys
  included. Tested by stalling a DMA engine on purpose: back 3.5 s later,
  still associated.
- Suspend and resume, and wake on WLAN: the system sleeps (suspend to idle)
  still associated and wakes on a magic packet, any frame for it, packet
  patterns, a disconnection, or an EAP or 4-way handshake from the AP. The
  driver answers the AP's group key rekeying itself meanwhile
  ([Wake on WLAN](#wake-on-wlan)). Suspend to RAM (`deep`) and hibernation
  cut the card's power; on resume the driver sets the bus up again and the
  station reconnects (tested in the VM: suspend to RAM, where QEMU resets
  the card on wake, and hibernation, where one of six restores ended in a
  reset of the VM 10 s later, cause unknown; see
  [the test record](docs/wowlan-2026-12-23.md)). With Broadcom's wake
  microcode installed, suspend to RAM keeps the station associated and
  wakes on WLAN too ([Suspend to RAM](#suspend-to-ram); tested in the VM,
  and on bare metal with a magic packet).

**Not supported** (each a further port of b43-next code):
- TX A-MSDUs, which b43-next sends; probably the main reason for its 12 %
  higher upload on 5 GHz (not measured separately).
- Power save, AP/mesh/IBSS and monitor modes, radar detection, TX
  beamforming (off by default in b43-next too).
- LEDs and rfkill.

**Known issues:**
- Reconnecting takes about 4 s against b43-next's 2: the AP leaves the
  first DHCP request after association unanswered, though it acknowledges
  it on the air, and the client repeats it 2 s later. b43-next sees this
  in 2 of 8 reconnects, the Rust driver every time. The cause is not known.
- At legacy (non-HT) rates on 2.4 GHz, some uplink frames reached the wired
  host twice (about as many duplicates as link-layer retries); b43-next did
  not show this. With HT, which the AP uses, there were none. Not explained
  yet.

## Layout

| Path | What | Lines |
| --- | --- | --- |
| `hw/` | The hardware layer, independent of the kernel: the BCMA bus (`bcma/`), the D11 core, AC-PHY, radio 2069, DMA, the TX/RX frame paths and the mac80211 callbacks' hardware side (`b43/`); wake on WLAN: which frames wake the system, and the group key handshake (`wowlan.rs`), with its cryptography (`crypto.rs`), and the wake microcode for suspend to RAM (`b43/wowl.rs`). | 26,600, of which 3,000 generated |
| `linux/` | The kernel side: PCI driver, BAR0 window access, coherent DMA memory, mac80211 registration and callbacks, IRQ thread, TX work, system sleep. | 2,400 |
| `bcm4360.rs` | The module. | |
| `tools/replay/` | Replays b43-next's recorded register trace against `hw/` (userspace). | 650 |
| `tools/b43-trace/` | Instruments b43-next and records its register accesses on the card. | |
| `tools/nettest/` | The network test suite, run from a workstation against the test machine. | |
| `tools/*.py`, `gen_all.sh` | Regenerate the register constants and plain types from the b43-next headers (`gen_all.sh`); print a C function (`c_fn.py`); convert an ftrace capture (`trace_ops.py`). | |
| `tools/guest-build.sh` | Copies the tree to the test machine over ssh and builds it there. | |
| `tools/wake-firmware.py` | Extracts Broadcom's wake-on-WLAN microcode from its Windows driver (`make wake-firmware`). | |
| `firmware/` | Broadcom's b43 firmware for the card. | |
| `etc/` | The configuration `make install` puts in `/etc`. | |
| `docs/` | Test results; the wake microcode's interface. | |

`hw/` keeps b43-next's structure: one Rust function per C function, with
the same name and a `/// C: file.c:LINE` marker. The C `struct b43_wldev`,
`b43_wl`, `b43_bus_dev` and `b43_phy` are one `Dev`. The kernel's
`mac80211` structures stay in `linux/`; `hw/` sees mirrors of the fields it
uses.

`unsafe` appears in 153 blocks:
- 125 in `linux/`. Every call into the kernel's C API and every access to a
  structure mac80211 passes in is unsafe to Rust, and the kernel has no
  safe Rust API for mac80211. Each block has a `SAFETY:` comment.
- 25 in `hw/`, all in 4 of its 29 files:
  - 17 `zeroed()` constructors of plain-data structs, 16 of them
    generated;
  - 5 accessors of the coherent DMA buffers, which the device writes;
  - 3 that build the 65 KB `Dev` in place, too large for the kernel stack.
- 3 in `bcm4360.rs`: registering the PCI driver and setting the debug flag.

## Dependencies

- **Build:** a kernel built with `CONFIG_RUST`, with its build tree,
  including the Rust metadata in `rust/` (Arch Linux: `linux-headers`); the
  rustc the kernel was built with; `bindgen` and libclang; `make`. Tested
  with 7.3.9-arch1-1, rustc 1.100.1 and bindgen 0.73.2.
- **Rust crates:** only `core` and the kernel's own crates (`kernel`,
  `pin_init`, `macros`, `ffi`). `tools/replay` is a userspace program with
  no crate dependencies.
- **Kernel at run time:** the `mac80211` module (with `cfg80211`), and 72
  C functions of the PCI core, DMA API, interrupts, power management,
  firmware loader, workqueues, timers, socket buffers and mac80211 (25),
  plus the kernel crate's formatting code and its `rust_helper_*` shims. Nothing of `b43`,
  `b43-next`, `bcma` or `ssb`.
- **Firmware:** Broadcom's `b43/ucode42.fw`, `ac1initvals42.fw` and
  `ac1bsinitvals42.fw`, closed binaries that run on the chip's own
  processor, as for b43 and b43-next. They are in
  [firmware/](firmware/README.md). Optionally, for wake on WLAN in suspend
  to RAM, Broadcom's wake microcode, which `make wake-firmware` extracts
  from its Windows driver; it is not in the repository.

## How it was made, and how it is checked

1. The b43-next driver was instrumented to log every register access, and
   traced from `insmod` through a 2.4 GHz association and ping
   ([tools/b43-trace/](tools/b43-trace/)). 381 driver functions ran; their
   call closure is about 25,000 lines of C.
2. Those functions were translated mechanically, by the rules in
   [hw/PORTING.md](hw/PORTING.md).
3. `tools/replay` runs the Rust code against the trace. Reads return the
   values the card returned to b43-next, and every write must match in
   order and value. Two full start/stop cycles of the interface match all
   157,000 register accesses, through:
   - probe, firmware upload and core init;
   - PHY init, channel switch and calibration;
   - interface, QoS and configuration calls.

   The replay stops at the scan's first channel switch, which depends on
   noise samples taken in the interrupt thread; the replay does not emulate
   interrupts yet.

The replay needs Rust (cargo) and `zstd`; it uploads the firmware in
`firmware/b43/`, as the driver does:

```sh
tools/replay/run.sh
```

The DMA rings, TX/RX paths, key installation, block ack sessions, 5 GHz
operation and kernel glue are not in the trace; they were tested on the
card with the network suite ([tools/nettest/](tools/nettest/)).

## Install

The kernel must be built with Rust support (`CONFIG_RUST=y`, as Arch
Linux's is), and the module must be built with the same rustc as the kernel;
`make` checks both. On Arch Linux:

```sh
sudo pacman -S --needed base-devel linux-headers rust rust-bindgen clang git
git clone git@github.com:hi-usui/bcm4360-rust.git
cd bcm4360-rust
make
sudo make install
sudo reboot
```

`make` generates `linux/kbindings.rs` from the kernel's headers and builds
`bcm4360.ko`. objtool warns that four functions fall through to the next
one: each ends in Rust's division-by-zero panic, which objtool does not
know never returns; the warning is harmless. `make install` installs:
- the module, in `/lib/modules/<kernel>/extra/`;
- the firmware, in `/lib/firmware/b43/` (`firmware/`, Broadcom's
  microcode 784.2, which b43-next runs too); a different file already there
  is kept as `<file>.~1~`;
- `/etc/modprobe.d/bcm4360.conf`, which blacklists `b43_next`, `bcma`
  (b43's bus) and `wl`, the other drivers of this card. udev then loads
  only bcm4360 for it, by its PCI ID, and systemd does not load the others
  at boot even when a file in `/etc/modules-load.d` lists them.

After the reboot bcm4360 has the card, and NetworkManager (or
wpa_supplicant) connects as with any Wi-Fi driver.

Without rebooting: `sudo rmmod b43_next b43 bcma wl 2>/dev/null; sudo
modprobe bcm4360`. `sudo make uninstall` removes the module and the
blacklist (the firmware stays), and the previous driver gets the card
again at the next boot. The module is built for one kernel: after a kernel
update, run `make clean && make && sudo make install` again.
`modprobe bcm4360 debug=1` prints the hardware layer's debug messages.

Loading the module taints the kernel (`O`, out of tree; `E`, unsigned), as
any module built outside the kernel's own build does. A kernel that only loads
signed modules (Secure Boot lockdown, `module.sig_enforce=1`) needs it
signed with a key it trusts.

`tools/guest-build.sh` builds on a test machine over ssh;
`tools/nettest/net-test.py --help` describes the network tests.

## Wake on WLAN

With wake on WLAN on, the system sleeps (suspend to idle) still associated,
and a frame that matches a trigger wakes it, in about a second. In
NetworkManager, for a connection:

```sh
sudo nmcli connection modify <connection> 802-11-wireless.wake-on-wlan "magic, disconnect"
sudo nmcli connection up <connection>
```

or with `sudo iw phy <phy> wowlan enable magic-packet disconnect` (the phy:
`cat /sys/class/net/<interface>/phy80211/name`), or wpa_supplicant's
`wowlan_triggers`. Then `systemctl suspend`. The triggers:

| Trigger | `iw` | NetworkManager | Wakes on |
| --- | --- | --- | --- |
| Magic packet | `magic-packet` | `magic` | 6 bytes of 0xFF and the card's address 16 times, anywhere in a data frame, unicast or broadcast: `etherwake <address>` or `wakeonlan <address>` from the LAN. |
| Disconnect | `disconnect` | `disconnect` | A deauthentication or disassociation from the AP. |
| Any | `any` | `any` | A data frame addressed to the card (as ethtool's `u`; broadcast and multicast frames, which a LAN sends all the time, do not count), and every trigger below but patterns. The router's checks of the card's address (ARP, neighbour discovery), which follow traffic to it for a while, count too. |
| Patterns | `patterns [offset+]bytes ...` | - | Up to 8 patterns of 1 to 128 bytes, at offsets up to 1400, in a data frame seen as an Ethernet frame (destination, source, EtherType, payload), whatever its destination; `-` matches any byte. `patterns ff:ff:ff:ff:ff:ff` wakes on broadcasts (ethtool's `b`), `12+08:06` on ARP. |
| EAP identity request | `eap-identity-request` | `eap-identity-request` | An EAP Request/Identity from the AP: an 802.1X (Enterprise) network authenticating the station again. |
| 4-way handshake | `4way-handshake` | `4way-handshake` | A 4-way handshake from the AP, which renews the pairwise key. |
| GTK rekey failure | `gtk-rekey-failure` | `gtk-rekey-failure` | A group key handshake the driver could not answer (below). |

`iw event` shows what woke the system ("WoWLAN wakeup"), with the frame for
a magic packet, a pattern or `any`; the driver logs it too.

Group key rekeying: an AP renews its group key every so often (the test AP:
daily), in a handshake every station must answer or be disconnected. While
the system sleeps, the driver answers it: it checks the AP's message (MIC
with the KCK, replay counter), decrypts the new key with the KEK, installs
it in the hardware and sends the AP the reply under the pairwise key. On
resume, mac80211 gets the new key and its packet number, and wpa_supplicant
the new replay counter ("Rekey offload event" in its log). The KCK and KEK
come from wpa_supplicant after each handshake, on WPA2 and WPA3 networks,
Personal or Enterprise, with CCMP-128 (tested: WPA2-Personal). The
cryptography, SHA-1, HMAC, AES-128, AES-CMAC and the AES key wrap, is in
`hw/crypto.rs`, with no table lookups or branches on secret data. Where the
driver cannot answer (another cipher, Suite B, a wrong MIC), it wakes the
system with `gtk-rekey-failure` if armed; otherwise the AP ends up
disconnecting the station, which `disconnect` wakes on.

The station stays associated while the system sleeps: the microcode
receives as usual, and the driver's interrupt thread, which runs on in
suspend to idle, checks every frame (`hw/wowlan.rs`) and drops it. On a
protected network only frames the hardware decrypted count, as mac80211
takes no others (anyone in radio range can send an unprotected one), so the
cipher must be one the hardware decrypts: CCMP (WPA2, WPA3) or WEP, not
TKIP or GCMP. EAP and handshake frames count only with the AP's own address
as their source. Every received frame wakes a CPU briefly.

Not supported:
- `rfkill-release`: the driver has no rfkill.
- `net-detect`, waking when a known network appears: it would need the
  driver to scan while mac80211 sleeps.
- `tcp`, keeping a TCP connection alive and waking on its data: the card
  would have to send the connection's packets itself.

Limits:
- Suspend to idle, and suspend to RAM with the wake microcode
  ([below](#suspend-to-ram)). Without it, `cat /sys/power/mem_sleep` must
  show `[s2idle]`; where the default is `deep`, `echo s2idle >
  /sys/power/mem_sleep` (until the next boot) or boot with
  `mem_sleep_default=s2idle`. Otherwise, in suspend to RAM and
  hibernation, the CPUs and the driver stop and the card loses power, so
  the driver suspends the usual way, disconnected, and the station
  reconnects after resume: a magic packet did not wake the VM from suspend
  to RAM. Of systemd's combined modes, suspend-then-hibernate wakes on WLAN
  until it switches to hibernation; hybrid-sleep does not: the station
  disconnects when the image is taken and is not associated when the
  system then suspends. Suspend to RAM with standby (`shallow`, ACPI S1) is
  offered neither by QEMU nor by the test host.
- NetworkManager takes Wake-on-LAN devices down after every wake to
  recheck them, so it reconnects (8 to 9 s here), to whichever connection
  it picks. With wpa_supplicant alone, the association continues.
- No wake when the AP disappears without deauthenticating the station.
- After each wake, mac80211 reports a beacon loss (`iw event`: "CQM event:
  beacon loss"), as it saw no beacons while the system slept, and probes
  the AP; the association continues.
- Any machine on the LAN can wake it, as with any wake on LAN: with a magic
  packet, a frame that matches a pattern or, with `any`, any frame for it.
  An AP that passes on EAPOL frames from its LAN with its own address as
  the source, as the test AP does, lets it trigger `eap-identity-request`,
  `4way-handshake` and `gtk-rekey-failure` too. No one without the keys can
  make the driver install a group key.

Tests: [docs/wowlan-2026-12-23.md](docs/wowlan-2026-12-23.md);
`tools/nettest/net-test.py --only wowlan` repeats one.

### Suspend to RAM

In suspend to RAM (`deep`, ACPI S3) the CPUs stop and the card's PCIe link
goes down, so the driver cannot watch the frames. Broadcom's own drivers
then hand the job to the card: they load a second, wake-on-WLAN microcode,
which keeps the station associated on its own and wakes the system through
PCIe PME. This driver does the same when that microcode is installed:

```sh
make wake-firmware
sudo make install
sudo modprobe -r bcm4360 && sudo modprobe bcm4360
```

`make wake-firmware` downloads Broadcom's Windows driver 7.77.119.0 from
the Microsoft Update Catalog (4.8 MB; or `DRIVER=` its `.cab` or
`bcmwl63a.sys`), checks its hash, and writes the four files to
`firmware/b43/`, as b43-fwcutter does the normal microcode from wl. They
are Broadcom's and not in this repository. The driver loads them at probe
("WoWLAN: wake microcode found").

At suspend to RAM, with wake on WLAN armed, the driver then stops the
device without powering the radio down, loads the wake microcode in place
of the normal one with the association's keys, and lets the PCI core put
the card in D3hot with PME enabled. It wakes on:

| Trigger | Wakes on |
| --- | --- |
| `magic-packet` | A magic packet for the card's address. |
| `disconnect` | A deauthentication or disassociation, 8 missed beacons, or the AP restarting (its TSF going back). |
| `eap-identity-request`, `4way-handshake`, `gtk-rekey-failure` | As in suspend to idle. |
| `any` | All of the above. |

On resume the driver reads the reason, restarts the card with the normal
microcode, and mac80211 restores the association as it was, or disconnects
if the reason says it is gone: a deauthentication or disassociation (not
under management frame protection, where anyone could have sent it), a
beacon loss or a failed group key handshake. `iw event` shows the wakeup,
the kernel log its reason ("woken from suspend to RAM by a magic packet").
How the microcode is set up: [docs/wake-microcode.md](docs/wake-microcode.md).

Limits, beyond suspend to idle's:
- Tested mostly in the VM ([docs/wowlan-s3-2026-12-24.md](docs/wowlan-s3-2026-12-24.md)):
  magic packets (unicast and broadcast), an EAP identity request, a 4-way
  handshake and a deauthentication woke it with the right reason, and the
  association continued through QEMU's suspend to RAM; beacon loss and
  `gtk-rekey-failure` were not tried. VFIO keeps the guest from enabling
  the card's PME, so libvirt woke the VM. On bare metal, a magic packet
  woke the test machine from suspend to RAM through the card's PCIe PME
  (once; its board keeps the slot powered and passes PME on, which not
  every board does). Five times while
  the resume was being worked out, an access to the card never completed
  and the VM's host hung; with the final resume (the chip reset after
  each wake) it went through 14 suspends without a problem (see the
  record). If the microcode does not start, the driver suspends the usual
  way, disconnected.
- No patterns, and `any` does not wake on data frames. The group key
  handshake is not answered, and a group key message alone does not wake
  the system: the AP disconnects the station at its next group key
  renewal, which wakes the system with `disconnect`.
- Open networks and CCMP only (the hardware must hold the pairwise key).
- The card needs power while the system sleeps: the board must keep its
  slot powered (firmware setup: wake on PCIe devices enabled, ErP off).
- The radio stays on (about as much power as when the system runs).
