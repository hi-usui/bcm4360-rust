# Network suite: the Rust driver and b43-next, 2026-12-22

`tools/nettest/net-test.py` on the test VM's BCM4360, from a Mac, against
the Lumiere AP (an OpenWrt router; 5 GHz: channel 36, 80 MHz; 2.4 GHz:
channel 1, 20 MHz), a host on the AP's wired LAN (IPv6 only)
and the internet. Each driver was loaded fresh for its run. The Rust module
is `bcm4360.ko` sha256 `57e907ad81adfff1…`, built from this tree; b43-next is
the VM's installed build of b43-next with two Rust components.

The b43-next 2.4 GHz soak first failed to connect its TCP stream (a harness
timeout right after the reload test); it was re-run alone, and that result is
in the table. The table is `tools/nettest/summary.py` of the runs' JSON
outputs.

After the repository's `make install` (a fresh clone, module sha256
`edd49b61695b66ec…`, which only adds the PCI alias) and a reboot, the suite
ran against the installed driver as it came up (`--no-load`) and passed
35/35 on 5 GHz: TCP 212 down / 251 up Mbit/s, internet 199 / 192, a
213 Mbit/s soak, and 3/3 reloads of the installed module.

Remaining differences:
- Upload on 5 GHz: the Rust driver sends no TX A-MSDUs (b43-next does):
  252 against 288 Mbit/s over one TCP stream.
- Reconnects take about 4 s instead of 2: the AP leaves the first DHCP
  request after association unanswered (it is acknowledged on the air), and
  the client repeats it after 2 s. With b43-next this happened in 2 of 8
  tries, with the Rust driver in 7 of 7. The two drivers send it at the same
  time after association, and neither loses received frames (no receive
  duplicates under load); the cause is not known.

| test | rust, Lumiere | b43next, Lumiere | rust, Lumiere-2g | b43next, Lumiere-2g |
| --- | --- | --- | --- | --- |
| **passed** | 35/35 | 35/35 | 35/35 | 35/35 |
| env | bcm4360 5180.0 MHz, signal -58 dBm, tx 585.0 MBit/s VHT-MCS 7 80MHz VHT-NSS 2 | b43_next 5180.0 MHz, signal -58 dBm, tx 243.0 MBit/s VHT-MCS 6 40MHz VHT-NSS 2 | bcm4360 2412.0 MHz, signal -34 dBm, tx 78.0 MBit/s MCS 12 | b43_next 2412.0 MHz, signal -33 dBm, tx 130.0 MBit/s MCS 14 short GI |
| ping_gw_v4 | loss 0.0% (500/500), dup 0, rtt avg 1.301 max 7.374 ms | loss 0.0% (500/500), dup 0, rtt avg 1.327 max 7.128 ms | loss 0.0% (500/500), dup 0, rtt avg 3.029 max 24.884 ms | loss 2.6% (487/500), dup 0, rtt avg 3.244 max 43.724 ms |
| ping_sizes_v4 | sizes 0:20/20 100:20/20 500:20/20 1000:20/20 1472:20/20 3000:20/20 8000:20/20 20000:20/20 | sizes 0:20/20 100:20/20 500:20/20 1000:20/20 1472:20/20 3000:20/20 8000:20/20 20000:20/20 | sizes 0:20/20 100:20/20 500:20/20 1000:20/20 1472:20/20 3000:19/20 8000:20/20 20000:20/20 | sizes 0:20/20 100:20/20 500:20/20 1000:20/20 1472:20/20 3000:20/20 8000:19/20 20000:20/20 |
| ping_flood_v4 | loss 0.0% (5000/5000), dup 0, rtt avg 0.778 max 10.947 ms | loss 0.0% (5000/5000), dup 0, rtt avg 0.748 max 14.226 ms | loss 0.02% (4999/5000), dup 0, rtt avg 1.127 max 33.795 ms | loss 0.08% (4996/5000), dup 0, rtt avg 1.053 max 32.923 ms |
| ping_router_v6 | loss 0.0% (200/200), dup 0, rtt avg 1.302 max 5.877 ms | loss 0.0% (200/200), dup 0, rtt avg 1.376 max 6.816 ms | loss 0.0% (200/200), dup 0, rtt avg 3.013 max 11.516 ms | loss 2.5% (195/200), dup 0, rtt avg 2.86 max 23.888 ms |
| ping_host_v6 | loss 0.0% (200/200), dup 0, rtt avg 1.525 max 9.917 ms | loss 0.0% (200/200), dup 0, rtt avg 1.474 max 10.147 ms | loss 0.0% (200/200), dup 0, rtt avg 3.521 max 29.676 ms | loss 4.0% (192/200), dup 0, rtt avg 3.182 max 24.293 ms |
| inbound_host_v6 | loss 0.0% (30/30), dup 0, rtt avg 4.435 max 74.88 ms | loss 0.0% (30/30), dup 0, rtt avg 2.593 max 27.048 ms | loss 0.0% (30/30), dup 0, rtt avg 6.866 max 71.988 ms | loss 3.33% (29/30), dup 0, rtt avg 6.748 max 107.162 ms |
| inbound_mac_routed_v6 | loss 0.0% (50/50), dup 0, rtt avg 8.782 max 12.926 ms | loss 0.0% (50/50), dup 0, rtt avg 9.416 max 13.544 ms | loss 0.0% (50/50), dup 0, rtt avg 11.332 max 27.985 ms | loss 0.0% (50/50), dup 0, rtt avg 10.973 max 35.507 ms |
| multicast_rx_v6 | 9/10 all-nodes echoes answered by fe80::193b:b5ad:b9d5:1978 | 9/10 all-nodes echoes answered by fe80::193b:b5ad:b9d5:1978 | 8/10 all-nodes echoes answered by fe80::7315:351e:39da:91b8 | 9/10 all-nodes echoes answered by fe80::7315:351e:39da:91b8 |
| broadcast_rx_v4 | 19/20 broadcast datagrams received | 17/20 broadcast datagrams received | 19/20 broadcast datagrams received | 20/20 broadcast datagrams received |
| dns | 18/18 queries answered (3 servers incl. IPv6, A and AAAA) | 18/18 queries answered (3 servers incl. IPv6, A and AAAA) | 18/18 queries answered (3 servers incl. IPv6, A and AAAA) | 18/18 queries answered (3 servers incl. IPv6, A and AAAA) |
| https_v4 | www.google.com=200/0.124999s archlinux.org=200/1.549565s www.cloudflare.com=200/0.158523s | www.google.com=200/0.132013s archlinux.org=200/1.073406s www.cloudflare.com=200/0.135755s | www.google.com=200/0.165817s archlinux.org=200/1.131198s www.cloudflare.com=200/0.679502s | www.google.com=200/0.167504s archlinux.org=200/1.084994s www.cloudflare.com=200/0.381383s |
| https_v6 | www.google.com=200/0.130154s archlinux.org=200/1.089390s www.cloudflare.com=200/0.130516s | www.google.com=200/0.125278s archlinux.org=200/1.088578s www.cloudflare.com=200/0.127109s | www.google.com=200/0.131442s archlinux.org=200/1.079872s www.cloudflare.com=200/0.408341s | www.google.com=200/0.130681s archlinux.org=200/1.110149s www.cloudflare.com=200/0.616284s |
| tcp_down_host_v6 | 211.63 Mbit/s (1 stream), per-second min 201.69 max 218.4, stalled seconds 0 | 211.07 Mbit/s (1 stream), per-second min 199.36 max 216.47, stalled seconds 0 | 27.2 Mbit/s (1 stream), per-second min 15.25 max 34.09, stalled seconds 0 | 27.54 Mbit/s (1 stream), per-second min 16.93 max 34.34, stalled seconds 0 |
| tcp_up_host_v6 | 252.27 Mbit/s (1 stream), per-second min 242.64 max 259.78, stalled seconds 0 | 287.62 Mbit/s (1 stream), per-second min 266.14 max 295.67, stalled seconds 0 | 34.42 Mbit/s (1 stream), per-second min 26.12 max 40.32, stalled seconds 0 | 26.57 Mbit/s (1 stream), per-second min 17.03 max 32.19, stalled seconds 0 |
| tcp_down_host_v6_x4 | 210.55 Mbit/s (4 streams), per-second min 204.43 max 216.18, stalled seconds 0 | 204.88 Mbit/s (4 streams), per-second min 193.58 max 211.97, stalled seconds 0 | 25.7 Mbit/s (4 streams), per-second min 15.88 max 31.99, stalled seconds 0 | 26.99 Mbit/s (4 streams), per-second min 14.67 max 32.83, stalled seconds 0 |
| tcp_up_host_v6_x4 | 246.37 Mbit/s (4 streams), per-second min 242.56 max 250.89, stalled seconds 0 | 274.1 Mbit/s (4 streams), per-second min 260.3 max 281.16, stalled seconds 0 | 37.82 Mbit/s (4 streams), per-second min 30.46 max 44.31, stalled seconds 0 | 26.87 Mbit/s (4 streams), per-second min 22.85 max 31.04, stalled seconds 0 |
| tcp_bidir_host_v6 | down 157.59 + up 75.13 Mbit/s | down 148.07 + up 96.27 Mbit/s | down 16.43 + up 8.67 Mbit/s | down 25.31 + up 1.39 Mbit/s |
| udp_up_5 | 5 Mbit/s offered, 5.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.319 ms | 5 Mbit/s offered, 5.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.145 ms | 5 Mbit/s offered, 5.0 received, loss 0.096%, reordered 0, dup 0, jitter 0.755 ms | 5 Mbit/s offered, 5.0 received, loss 0.048%, reordered 0, dup 0, jitter 8.462 ms |
| udp_up_15 | 15 Mbit/s offered, 15.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.07 ms | 15 Mbit/s offered, 15.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.147 ms | 15 Mbit/s offered, 15.0 received, loss 0.024%, reordered 0, dup 0, jitter 0.227 ms | 15 Mbit/s offered, 14.99 received, loss 0.048%, reordered 0, dup 0, jitter 0.196 ms |
| udp_up_overload | 400 Mbit/s offered, 304.15 received, loss 0.0%, reordered 0, dup 0, jitter 0.058 ms | 400 Mbit/s offered, 315.81 received, loss 0.0%, reordered 0, dup 0, jitter 0.044 ms | 60 Mbit/s offered, 47.07 received, loss 0.069%, reordered 0, dup 0, jitter 0.322 ms | 60 Mbit/s offered, 54.68 received, loss 0.114%, reordered 0, dup 0, jitter 0.237 ms |
| udp_up_small | 1.6 Mbit/s offered, 1.6 received, loss 0.0%, reordered 0, dup 0, jitter 0.149 ms | 1.6 Mbit/s offered, 1.6 received, loss 0.0%, reordered 0, dup 0, jitter 0.14 ms | 1.6 Mbit/s offered, 1.6 received, loss 0.0%, reordered 0, dup 0, jitter 0.181 ms | 1.6 Mbit/s offered, 1.6 received, loss 0.006%, reordered 0, dup 0, jitter 0.207 ms |
| udp_down_5 | 5 Mbit/s offered, 5.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.237 ms | 5 Mbit/s offered, 5.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.049 ms | 5 Mbit/s offered, 5.0 received, loss 0.0%, reordered 0, dup 0, jitter 1.048 ms | 5 Mbit/s offered, 5.0 received, loss 0.024%, reordered 0, dup 0, jitter 0.447 ms |
| udp_down_15 | 15 Mbit/s offered, 15.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.172 ms | 15 Mbit/s offered, 15.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.114 ms | 15 Mbit/s offered, 15.0 received, loss 0.024%, reordered 0, dup 0, jitter 0.251 ms | 15 Mbit/s offered, 15.0 received, loss 0.0%, reordered 0, dup 0, jitter 0.213 ms |
| udp_down_overload | 400 Mbit/s offered, 268.06 received, loss 32.985%, reordered 0, dup 0, jitter 0.035 ms | 400 Mbit/s offered, 286.59 received, loss 28.351%, reordered 0, dup 0, jitter 0.035 ms | 60 Mbit/s offered, 31.9 received, loss 46.837%, reordered 0, dup 0, jitter 0.454 ms | 60 Mbit/s offered, 32.49 received, loss 45.851%, reordered 0, dup 0, jitter 0.463 ms |
| udp_down_small | 1.6 Mbit/s offered, 1.6 received, loss 0.0%, reordered 0, dup 0, jitter 0.081 ms | 1.6 Mbit/s offered, 1.6 received, loss 0.0%, reordered 0, dup 0, jitter 0.345 ms | 1.6 Mbit/s offered, 1.6 received, loss 0.144%, reordered 0, dup 0, jitter 0.35 ms | 1.6 Mbit/s offered, 1.6 received, loss 0.006%, reordered 0, dup 0, jitter 0.318 ms |
| integrity_down_v6 | 50331648 bytes, 0 corrupt | 50331648 bytes, 0 corrupt | 50331648 bytes, 0 corrupt | 50331648 bytes, 0 corrupt |
| integrity_up_v6 | 50331648 bytes, 0 corrupt | 50331648 bytes, 0 corrupt | 50331648 bytes, 0 corrupt | 50331648 bytes, 0 corrupt |
| integrity_internet_v4 | 63798008 bytes over IPv4 at 197.0 Mbit/s, sha256 matches | 63798008 bytes over IPv4 at 174.2 Mbit/s, sha256 matches | 63798008 bytes over IPv4 at 24.7 Mbit/s, sha256 matches | 63798008 bytes over IPv4 at 28.9 Mbit/s, sha256 matches |
| internet | down 196.4 Mbit/s, up 157.9 Mbit/s | down 188.3 Mbit/s, up 200.1 Mbit/s | down 26.9 Mbit/s, up 25.9 Mbit/s | down 25.9 Mbit/s, up 36.0 Mbit/s |
| scan_under_load | scan found 5 BSSs during the transfer; 111.54 Mbit/s (1 stream), per-second min 11.79 max 216.66, stalled seconds 0; associated after: True | scan found 7 BSSs during the transfer; 114.58 Mbit/s (1 stream), per-second min 12.78 max 219.2, stalled seconds 0; associated after: True | scan found 6 BSSs during the transfer; 15.37 Mbit/s (1 stream), per-second min 0.0 max 34.57, stalled seconds 1; associated after: True | scan found 5 BSSs during the transfer; 14.93 Mbit/s (1 stream), per-second min 0.0 max 35.94, stalled seconds 1; associated after: True |
| reconnect_cycles | 5/5 reconnects, seconds to connected: [4.02, 3.96, 3.95, 4.01, 4.08] | 5/5 reconnects, seconds to connected: [2.04, 2.03, 1.97, 2.04, 1.97] | 5/5 reconnects, seconds to connected: [3.93, 3.93, 3.97, 3.94, 3.95] | 5/5 reconnects, seconds to connected: [3.94, 1.98, 3.95, 3.95, 1.96] |
| reload_cycles | 3/3 driver reloads, seconds to connected: [10.76, 10.25, 10.26] | 3/3 driver reloads, seconds to connected: [8.27, 8.41, 10.12] | 3/3 driver reloads, seconds to connected: [10.38, 10.4, 17.46] | 3/3 driver reloads, seconds to connected: [8.09, 8.13, 8.51] |
| soak | 5 min: tcp 212.6 Mbit/s (1 stream), per-second min 181.39 max 221.34, stalled seconds 0; ping loss 0.07% (1499/1500), dup 0, rtt avg 21.951 max 52.555 ms | 5 min: tcp 207.4 Mbit/s (1 stream), per-second min 12.33 max 222.11, stalled seconds 0; ping loss 0.13% (1498/1500), dup 0, rtt avg 25.354 max 399.844 ms | 5 min: tcp 25.04 Mbit/s (1 stream), per-second min 9.97 max 34.5, stalled seconds 0; ping loss 1.0% (1485/1500), dup 0, rtt avg 36.253 max 182.776 ms | 5 min: tcp 26.33 Mbit/s (1 stream), per-second min 10.5 max 35.71, stalled seconds 0; ping loss 0.27% (1496/1500), dup 0, rtt avg 38.031 max 170.607 ms |
| kernel_log | 0 kernel log lines of concern | 0 kernel log lines of concern | 0 kernel log lines of concern | 0 kernel log lines of concern |

Runs: rust, Lumiere: rust-5g started 2026-12-22T17:31:20Z; b43next, Lumiere: b43next-5g-baseline started 2026-12-22T17:19:55Z; rust, Lumiere-2g: rust-2g started 2026-12-22T17:43:03Z; b43next, Lumiere-2g: b43next-2g-baseline started 2026-12-22T15:30:02Z (with net-test-b43next-2g-soak-20261222T182126Z.json)
