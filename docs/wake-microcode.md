# Wake on WLAN in suspend to RAM: the wake microcode

In suspend to RAM the host's CPUs stop and the card's PCIe link goes down,
so the driver cannot watch frames as it does in suspend to idle
(`hw/wowlan.rs`). Broadcom's own drivers handle this with a second
microcode for the D11 core, which stays associated on its own, matches
wake triggers and signals PCIe PME. `hw/b43/wowl.rs` loads it the way they
do. b43-next has no such code; this interface was worked out from
Broadcom's Windows driver 7.77.119.0 and Apple's macOS 13.6 driver
(`AirPortBrcmNIC`), which do the same for core revision 42, by our own
analysis of their machine code. Neither driver's code is in this
repository.

Both drivers prefer to run their offload firmware on the chip's ARM core;
the microcode below is their fallback, and the only path that does not need
that firmware.

## Firmware

`make wake-firmware` (`tools/wake-firmware.py`) downloads the Windows
driver from the Microsoft Update Catalog, checks its hashes and writes:

| File | Use |
| --- | --- |
| `b43/ucode42_aeswake.fw` | microcode when the pairwise key is AES-CCMP |
| `b43/ucode42_wowl.fw` | microcode on an open network |
| `b43/wakeac1initvals42.fw`, `b43/wakeac1bsinitvals42.fw` | their initial values |

They are Broadcom's, like `ucode42.fw`, and not in the repository. The
driver loads them at probe if present (`request_firmware_direct`).

## Arming (`b43_wowl_enable()`)

1. Read the channel word (SHM `0xa0`) and the association's AES keys
   (from the running microcode's key table), stop the device as
   `b43_op_stop()` would, but leave the D11 core, PHY and radio running
   on the channel: interrupts masked, DMA engines reset and freed.
2. Load the microcode: MACCTL := `0x406` (`IHR_ENABLED | PSM_JMP0 |
   PSM_RUN`); the words to microcode memory from 0; MACINTSTATUS := all
   ones; MACCTL := `0x04020402` (`AWAKE | INFRA | IHR_ENABLED | PSM_RUN`);
   wait up to 1 s for it to suspend itself (MACINTSTATUS bit 0). Then the
   initial values and the band's.
3. Finish: SHM `0x16` := core revision; slot time; SHM `0x44`/`0x46` :=
   fallback limits; the five host flag words (`0x5e`, `0x60`, `0x62`,
   `0x78`, `0xd4`) with bit 4 of the second cleared and, with keys, bit 14
   of the first set; MACCTL `DISCPMQ`; dynamic clock; SHM `0x94` :=
   synthesizer power-up delay.
4. BSS: SHM `0xb6` := 0 (wake for every DTIM), pre-TBTT (`0x96`), SHM
   `0x12` := DTIM period, `0x5c` := 10, `0xa0` := the channel word, `0x64`
   := `0x480`, `0xc4` := AID.
5. Configuration block at 2 × SHM `0x9e`: its first five words and the two
   keep-alive periods (`+0x1e`, `+0x20`) cleared: no keep-alive frames.
6. Magic packet: the station's address at SHM `0x4ae` (three
   little-endian words) and, shifted by a byte, at `0x4a8` (bytes 1-2,
   3-4, 5-0). Pattern count (SHM `0x35e`) := 0. Beacon loss: SHM `0xd8` :=
   8 beacons.
7. Keys: group keys in slots 0-3 (their index), the pairwise key in slot 4,
   at 2 × (SHM `0x56` & `0x7fff`) + 16 × slot; per slot, SHM `0x36c` + 2 ×
   slot := slot × 16 + 5 (AES-CCMP), receive counters at `0x400` + 24 ×
   slot and `0x318` + 14 × slot cleared (any packet number is taken);
   the pairwise key's address match entry (row 0) holds the AP's address.
   SHM `0xd2` := group cipher | pairwise cipher × 256.
8. A null-data template for the AP at template RAM `0x18` (a 12-byte PLCP
   area, then the frame) and its 42-byte transmit context at SHM `0x70c`
   (MAC and PHY TX control, PLCP, flags, header length); the pairwise
   key's next transmit packet number at SHM `0x7aa` (low 16 bits, then
   high 32).
9. Arm: SHM `0xd6` := 0, SHM `0xd4` := the wake flags; enable the MAC,
   awake; the D11 core's wrapper I/O control bit 14 (PME enable); the PCIe
   core's clock control bits `SPERST | DISSPROMLD`, so that the chip keeps
   running through the host's PERST#.

The PCI core then puts the card in D3hot with PME enabled and enables
wakeup on its root port (`pci_prepare_to_sleep()`): the driver leaves its
config space unsaved for this (`pci_suspend()`).

## Wake flags (SHM `0xd4`) and reason (SHM `0xd6`)

The bits of Linux brcmfmac's `BRCMF_WOWL_*`:

| Bit | Flag | Armed for |
| --- | --- | --- |
| 0 | `MAGIC` | `magic-packet` |
| 2 | `DIS` | `disconnect`: deauthentication or disassociation |
| 3 | `RETR` | `disconnect`: the AP's TSF went backwards (restarted) |
| 4 | `BCN` | `disconnect`: 8 beacons missed |
| 6 | `M1` | `4way-handshake` |
| 7 | `EAPID` | `eap-identity-request` |
| 10 | `GTK_FAILURE` | `gtk-rekey-failure` |

`any` arms all of them. On resume, SHM `0xd6` holds the reason in the same
bits (0 or `0xffff`: none), and bit 15 when the frame that woke it was
broadcast (a magic packet sent to `ff:ff:ff:ff:ff:ff` gives `0x8001`).
`DIS`, `BCN` and `GTK_FAILURE` mean the association is gone, as Broadcom's
drivers take them, and the driver has mac80211 disconnect
(`ieee80211_resume_disconnect()`); `RETR` does not (the AP may still know
the station; if not, it says so when the station next sends). With
management frame protection, `DIS` alone does not either: the microcode
does not check that the deauthentication or disassociation was protected,
so anyone in range could have sent it. The wakeup is reported either way.

## Resume (`b43_wowl_disable()`)

The host's PERST# in suspend to RAM (in a VM, QEMU's reset of the link at
the wake) resets the PCIe core, which the rest of the chip survives. The
PCI core brings the card back to D0; the driver's `pci_resume()` then:
1. Sets the PCIe core up again (bcma's PCIe init). Back at its defaults,
   on chip revision 3 it no longer asks for the HT clock.
2. If the D11 core is still up (the card kept its power), forces its clock
   to HT (the wake microcode runs it dynamic), then reads the wake reason
   and the pairwise key's next packet number (SHM `0x7aa`) and clears PME
   enable.
3. Resets the D11 core without the PHY's shutdown: the wake microcode
   answers no suspend request (MACCTL `ENABLED` cleared, no
   `MAC_SUSPENDED`), and the PHY's shutdown could wait on a radio access
   it left unfinished.
4. Clears `SPERST | DISSPROMLD` and resets the chip through the PMU
   watchdog (ChipCommon `0x634` := 2, then 100 ms), as Broadcom's offload
   path resets this chip (revision 3 and earlier) after a wake and
   brcmfmac resets its chips; the PCIe link and the configuration space
   stay (written back all the same). Then the bus is set up again, as
   after a loss of power.

Before steps 1 and 2 were added, the test machine hung once at a wake:
the root port logged a completion timeout for a read of the card. With
step 3 alone and no chip reset, a DMA engine once did not stop later,
which led to the same. That the watchdog leaves the D11 core as it is
showed when step 3 was missing: after the reset, the normal microcode
would not start (no revision in SHM, "Microcode not responding").

The PHY is set up in full at the next start. The interface is forgotten;
the station table keeps its entries, as mac80211 keeps its stations and,
with `any`, their block ack sessions. mac80211 then gets 1 from `resume`,
starts the device again with the normal microcode and restores the
interface, the station and the keys (`ieee80211_reconfig()`), past the
packet number the wake microcode used.

If the system crashed or rebooted while armed, `SPERST` would stay set and
the chip would survive every later PERST#; the driver clears it at probe
("PCIe clock control … left from a suspend to RAM that did not end"), with
the `DISSPROMLD` set beside it, except where bcma's PERST# workaround for
chip revisions above 3 sets that bit itself.

## Differences from Broadcom's drivers

- The station stays awake (MACCTL `AWAKE`, no `HWPS`): the driver has no
  power save, so the AP sends to it at once, as before the suspend, and no
  PS-Poll template is needed.
- No packet patterns, ARP or neighbour discovery offload, keep-alive
  frames or group key rekeying (`KEYROT`). Without `KEYROT` the microcode
  does not look at group key messages at all: one with a wrong MIC does
  not wake the system (tested). The AP, unanswered, then deauthenticates
  the station, which `disconnect` wakes on.
- `SPERST | DISSPROMLD` are set, and the chip is reset through the PMU
  watchdog at resume: Broadcom's drivers do both only on their ARM offload
  path.
- Receive replay counters are not carried over: a replayed frame can wake
  the system, but is not passed on.
