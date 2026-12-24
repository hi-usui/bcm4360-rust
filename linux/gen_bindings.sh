#!/bin/sh
# SPDX-License-Identifier: GPL-2.0
# Generates linux/kbindings.rs from the target kernel's headers (bindgen).
# Only exported functions are listed: static inlines are reimplemented in
# linux/sys.rs.
set -eu
k=${KDIR:-/lib/modules/$(uname -r)/build}
here=$(dirname "$0")
out=${1:-$here/kbindings.rs}
bindgen "$here/kbindings.h" --use-core --ctypes-prefix core::ffi --no-layout-tests \
  --no-doc-comments --default-enum-style consts --no-prepend-enum-name \
  --allowlist-type 'ieee80211_(hw|ops|rx_status|tx_info|tx_rate|channel|rate|supported_band|conf|vif|bss_conf|vif_cfg|tx_queue_params|tx_control|txq|sta|key_conf)' \
  --allowlist-type 'cfg80211_chan_def|wiphy|sk_buff|pci_driver|pci_device_id|pci_dev|firmware|work_struct|delayed_work|irqreturn' \
  --allowlist-type 'cfg80211_wowlan|cfg80211_wowlan_wakeup|wiphy_wowlan_support|dev_pm_ops' \
  --allowlist-function 'ieee80211_(queue_delayed_work|handle_wake_tx_queue|alloc_hw_nm|register_hw|unregister_hw|free_hw|rx_irqsafe|tx_status_irqsafe|free_txskb|queue_work|stop_queue|wake_queue|stop_queues|wake_queues|emulate_add_chanctx|emulate_remove_chanctx|emulate_change_chanctx|emulate_switch_vif_chanctx|send_bar|stop_tx_ba_cb_irqsafe|report_wowlan_wakeup|resume_disconnect|restart_hw|gtk_rekey_add|gtk_rekey_notify|set_key_rx_seq)' \
  --allowlist-function '__pci_register_driver|pci_unregister_driver|pci_enable_device|pci_disable_device|pci_set_master|pci_clear_master|pci_request_regions|pci_release_regions|pci_iomap|pci_iounmap|pci_alloc_irq_vectors|pci_free_irq_vectors|pci_irq_vector|pci_read_config_dword|pci_write_config_dword|pcie_set_readrq|pci_save_state|pci_restore_state|pci_try_reset_function|pci_reset_function_locked' \
  --allowlist-function 'request_threaded_irq|free_irq|dma_alloc_attrs|dma_free_attrs|dma_set_mask|dma_set_coherent_mask|request_firmware|request_firmware_direct|release_firmware|__netdev_alloc_skb|skb_put|sk_skb_reason_drop|dev_kfree_skb_any_reason|__udelay|msleep|usleep_range_state|ktime_get|timer_init_key|delayed_work_timer_fn|cancel_delayed_work_sync' \
  --allowlist-function 'device_set_wakeup_capable|device_set_wakeup_enable|pm_wakeup_dev_event' \
  --allowlist-var 'jiffies|pm_suspend_target_state' \
  -- -x c -std=gnu11 -fms-extensions -D__KERNEL__ -DMODULE -DCC_USING_FENTRY \
  '-DKBUILD_MODNAME="bcm4360"' -Wno-everything -include "$k/include/linux/kconfig.h" \
  -I"$k/arch/x86/include" -I"$k/arch/x86/include/generated" -I"$k/include" \
  -I"$k/arch/x86/include/uapi" -I"$k/arch/x86/include/generated/uapi" \
  -I"$k/include/uapi" -I"$k/include/generated/uapi" > "$out.tmp"
# Kernel builds deny unsafe operations outside unsafe blocks; bindgen's
# __IncompleteArrayField helpers have two.
python3 - "$out.tmp" <<'PY'
import sys, pathlib
p = pathlib.Path(sys.argv[1]); s = p.read_text()
for old, new in [
    ('        ::core::slice::from_raw_parts(self.as_ptr(), len)',
     '        unsafe { ::core::slice::from_raw_parts(self.as_ptr(), len) }'),
    ('        ::core::slice::from_raw_parts_mut(self.as_mut_ptr(), len)',
     '        unsafe { ::core::slice::from_raw_parts_mut(self.as_mut_ptr(), len) }'),
]:
    s = s.replace(old, new)
p.write_text(s)
PY
mv "$out.tmp" "$out"
