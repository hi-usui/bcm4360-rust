# Firmware

The driver loads Broadcom's b43 firmware for the D11 core revision 42 of the
BCM4360. These three files are that firmware, as b43-fwcutter writes it from
Broadcom's wl driver: microcode revision 784.2 (2012-08-15 21:43:22) and its
initial values. They are Broadcom's, not covered by this repository's
license. `make install` puts them in `/lib/firmware/b43/`.

| File | sha256 |
| --- | --- |
| `b43/ucode42.fw` | `ab977428a2f62f36ed986851ebead1cd50aa0186ca11f91d7b6886683c70d269` |
| `b43/ac1initvals42.fw` | `db94d13f5bdf31d1cfcaa1a9e376df6813c1d670da3e37d2361cd264d3beba15` |
| `b43/ac1bsinitvals42.fw` | `c00e1b0dae0822f0d8272d0a1b9f80bbdb94c7b42fd16fd028760a0b36831234` |

The driver is written for microcode 784; b43-next also runs 832 and 928,
which this port does not.

For wake on WLAN in suspend to RAM the driver also loads, if present,
Broadcom's wake-on-WLAN microcode for the same core:
`b43/ucode42_wowl.fw`, `b43/ucode42_aeswake.fw`, `b43/wakeac1initvals42.fw`
and `b43/wakeac1bsinitvals42.fw`. They are not in this repository:
`make wake-firmware` (`tools/wake-firmware.py`) extracts them from
Broadcom's Windows driver 7.77.119.0, checking their hashes, and
`make install` installs them when they are here.
