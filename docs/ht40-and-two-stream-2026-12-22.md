# 40 MHz operation, the Rust driver and b43-next, 2026-12-22

The Lumiere AP is set to 40 MHz on 2.4 GHz and 80 MHz on 5 GHz, but its
2.4 GHz BSS runs at 20 MHz: its beacon's HT operation says "secondary channel
offset: no secondary, STA channel width: 20 MHz". hostapd's 20/40 MHz
coexistence check found overlapping networks (a neighbour's on channel 3
using 40 MHz, another's on channel 6) and fell back to 20 MHz, as it does
unless 40 MHz is forced. So the network suite's 2.4 GHz runs were at
20 MHz with both drivers.

The 5 GHz BSS allows HT40 on channels 36+40 (HT operation: secondary channel
offset above). A station with VHT disabled operates there at 40 MHz. With
NetworkManager releasing wlan0, wpa_supplicant 2.12 was run by hand with
`disable_vht=1` for the Lumiere 5 GHz BSSID, the WPA2 passphrase hashed into
a root-only file that was deleted afterwards. Same steps for
both drivers, one after the other:

| | Rust (`bcm4360.ko` 57e907ad…) | b43-next |
| --- | --- | --- |
| Channel | 36 (5180 MHz), width 40 MHz, center 5190 MHz | the same |
| WPA2 | COMPLETED, CCMP | the same |
| TX rate | HT MCS 7, 40 MHz, short GI (150 Mbit/s) | the same |
| Gateway ping, 200 at 50 ms | 0 % loss | 0 % loss |
| Wired LAN host ping (IPv6), 100 | 0 % loss | — |
| TCP to the wired LAN host, 15 s, down / up | 102.4 / 99.4 Mbit/s | 104.6 / 103.0 Mbit/s |
| kernel.org linux-3.0.tar.xz, 63,798,008 bytes over IPv4 | 112 Mbit/s, sha256 matches | 109 Mbit/s, sha256 matches |

The download's sha256 was compared with the same file fetched on the
workstation (prefix ef5e8c2dedb20a6e).

Two-stream transmission was also compared at fixed rates (`iw dev wlan0 set
bitrates`), 400 pings of 1400 bytes per round. The drivers behave the same.
- VHT NSS 2, MCS 0 at 5 GHz: 7, 12 and 4 retries per round with the Rust
  driver, 8, 6 and 6 with b43-next, no loss.
- VHT NSS 2, MCS 4: about a quarter of the frames retried, with both.
- VHT NSS 2, MCS 7 and MCS 9: every frame lost, with both.
- HT MCS 8 and MCS 9 at 2.4 GHz: every frame lost, with both.

One stream works at every MCS. Rate control therefore mostly sends one
stream (VHT-MCS 9, up to 433 Mbit/s) or two streams at low MCS. The
two-stream weakness is either the radio and antennas at this spot or the
AC-PHY code both drivers share, and it is not specific to the Rust port. An
earlier single round at VHT NSS 2 MCS 0 with the Rust driver gave 144
retries; the three repeats above did not reproduce it.
