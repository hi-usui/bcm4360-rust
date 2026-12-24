#!/bin/sh
# Capture a complete register-op trace of an instrumented b43-next (see
# instrument.py) from module load through 2.4 GHz association and a ping.
# Function entries (not the hot accessors) give each op its C context.
# Run as root in the guest: capture.sh <instrumented b43-next.ko> <outdir>
set -u
KO=$1; OUT=$2; T=/sys/kernel/tracing
mkdir -p "$OUT"
mark() { echo "MARK $*" > $T/trace_marker; echo "[$(date +%T)] $*"; }
nmcli con show Lumiere-2g >/dev/null 2>&1 || nmcli con clone Lumiere Lumiere-2g
nmcli con modify Lumiere-2g 802-11-wireless.band bg connection.autoconnect no
nmcli con modify Lumiere connection.autoconnect no
nmcli dev disconnect wlan0 2>/dev/null
rmmod b43_next 2>/dev/null; sleep 1
echo 0 > $T/tracing_on; echo nop > $T/current_tracer; echo > $T/trace
echo 393216 > $T/buffer_size_kb
echo 0 > $T/options/overwrite
echo ':mod:b43_next' > $T/set_ftrace_filter
HOT='b43_bus_bcma_* bcmn_host_pci_* b43_phy_read b43_phy_write b43_phy_maskset b43_phy_set b43_phy_mask b43_phy_ac_op_read b43_phy_ac_op_write b43_phy_ac_op_maskset b43_phy_ac_op_radio_read b43_phy_ac_op_radio_write b43_radio_* b43_shm_* actab_write_bulk_common b43_actab_* b43_ppr_* b43_tone_sample b43_cordic_rotate b43_phy_ac_loft_lut_base* op64_* b43_dma_tx_room b43_phy_ac_require_failed b43_phy_force_clock b43dbg b43info bcmn_chipco_pll_* bcmn_chipco_regctl_maskset b43_led* b43_mac_request_suspend* b43_power_saving_ctl_bits b43_dma_mapping_error b43_poison_rx_buf b43_rx_buf_is_poisoned b43_mhf_maskset b43_tx_rate_get b43_tx_sig b43_ampdu_tx_host b43_phy_ac_tbl_write_lock b43_phy_ac_tbl_write_unlock b43_phy_ac_tbl_write_gate b43_phy_ac_bbmult_peek b43_div_near b43_iq_mismatch b43_tx_ndbps* b43_tx_airtime b43_tx_rate_legacy b43_ofdm_airtime bcmn_device_uevent bcmn_erom_*'
set -f
for f in $HOT; do echo "$f:mod:b43_next" >> $T/set_ftrace_notrace || echo "notrace $f failed"; done
set +f
echo function > $T/current_tracer
echo 1 > $T/options/funcgraph-proc 2>/dev/null
echo 1 > $T/tracing_on
dmesg -C
mark insmod
insmod "$KO"
sleep 8
mark connect
nmcli -w 60 con up Lumiere-2g > "$OUT/nmcli.txt" 2>&1
mark connected
sleep 3
ping -c 5 -W 2 -I wlan0 192.168.0.1 > "$OUT/ping.txt" 2>&1
mark pinged
sleep 1
echo 0 > $T/tracing_on
cat $T/trace > "$OUT/trace.txt"
cat $T/per_cpu/cpu*/stats > "$OUT/stats.txt"
dmesg > "$OUT/dmesg.txt"
iw dev wlan0 link > "$OUT/link.txt" 2>&1
echo nop > $T/current_tracer; echo > $T/set_ftrace_filter; echo > $T/set_ftrace_notrace
echo 1408 > $T/buffer_size_kb
echo 1 > $T/options/overwrite
grep -c LOST "$OUT/trace.txt"
wc -l "$OUT/trace.txt"
