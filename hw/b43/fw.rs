// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `fw.c`: the microcode and initial values upload. The
//! files are in `dev.fw` whole, `struct b43_fw_header` included; requesting
//! them is the Linux glue's.


use super::*;

/// `sizeof(struct b43_fw_header)`: type, version, two pad bytes, `__be32 size`.
const B43_FW_HDR_LEN: usize = 8;

/// `be32_to_cpu(hdr->size)` of a firmware file.
pub fn b43_fw_hdr_size(file: &[u8]) -> u32 {
    match file.get(4..8) {
        Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
        None => 0,
    }
}

/// The data after the header.
pub fn b43_fw_data(file: &[u8]) -> &[u8] {
    file.get(B43_FW_HDR_LEN..).unwrap_or(&[])
}

/// `b43_print_fw_helptext`
fn b43_print_fw_helptext(error: bool) {
    if error {
        hw_err!("You must go to https://wireless.docs.kernel.org/en/latest/en/users/drivers/b43/developers.html#list-of-firmware and download the correct firmware for this driver version. Please carefully read all instructions on this website.\n");
    } else {
        hw_warn!("You must go to https://wireless.docs.kernel.org/en/latest/en/users/drivers/b43/developers.html#list-of-firmware and download the correct firmware for this driver version. Please carefully read all instructions on this website.\n");
    }
}

/// C: fw.c:54 — the firmware capabilities (open-source firmware only).
pub fn b43_fwcapa_read(dev: &mut Dev) -> u16 {
    warn_on(!dev.fw.opensource);
    b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_FWCAPA)
}

/// C: fw.c:438 — upload the microcode, start the PSM, read its revision and
/// pick its layout.
// glue: wiphy->fw_version ("rev.patch") and wiphy->hw_version (core_id);
// dev.queues is wl->hw->queues, set before (b43_request_firmware()).
pub fn b43_upload_microcode(dev: &mut Dev) -> i32 {
    let err: i32;

    'error: {
        // Jump the microcode PSM to offset 0
        let mut macctl = b43_read32(dev, B43_MMIO_MACCTL);
        warn_on(macctl & B43_MACCTL_PSM_RUN != 0);
        macctl |= B43_MACCTL_PSM_JMP0;
        b43_macctl_write(dev, macctl);
        // Zero out all microcode PSM registers and shared memory.
        if dev.phy.r#type as u32 != B43_PHYTYPE_LCN {
            for i in 0..64u16 {
                b43_shm_write16(dev, B43_SHM_SCRATCH, i, 0);
            }
            let mut i: u16 = 0;
            while i < 4096 {
                b43_shm_write16(dev, B43_SHM_SHARED, i, 0);
                i += 2;
            }
        }

        // Upload Microcode.
        let data = b43_fw_data(dev.fw.ucode);
        b43_shm_control_word(dev, B43_SHM_UCODE | B43_SHM_AUTOINC_W, 0x0000);
        for w in data.chunks_exact(4) {
            b43_write32(dev, B43_MMIO_SHM_DATA, u32::from_be_bytes([w[0], w[1], w[2], w[3]]));
            udelay(dev, 10);
        }

        // PCM data: none from core rev 11 on (dev->fw.pcm.data is NULL).

        b43_write32(dev, B43_MMIO_GEN_IRQ_REASON, B43_IRQ_ALL);

        // Start the microcode PSM
        b43_macctl_maskset(dev, !B43_MACCTL_PSM_JMP0, B43_MACCTL_PSM_RUN);

        // Wait for the microcode to load and respond
        let mut i: u32 = 0;
        loop {
            let tmp = b43_read32(dev, B43_MMIO_GEN_IRQ_REASON);
            if tmp == B43_IRQ_MAC_SUSPENDED {
                break;
            }
            i += 1;
            if i >= 20 {
                let psmdebug = b43_read32(dev, B43_MMIO_PSM_DEBUG);
                let shmrev = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODEREV);
                let shmpatch = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODEPATCH);
                hw_err!(
                    "Microcode not responding: IRQ reason 0x{:08X}, psmdebug 0x{:08X}, SHM rev 0x{:04X}.{}\n",
                    tmp, psmdebug, shmrev, shmpatch
                );
                b43_print_fw_helptext(true);
                err = -ENODEV;
                break 'error;
            }
            msleep(dev, 50);
        }
        // dummy read
        b43_read32(dev, B43_MMIO_GEN_IRQ_REASON);

        // Get and check the revisions.
        let fwrev = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODEREV);
        let fwpatch = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODEPATCH);
        let fwdate = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODEDATE);
        let fwtime = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_UCODETIME);

        if fwrev <= 0x128 {
            hw_err!("YOUR FIRMWARE IS TOO OLD. Firmware from binary drivers older than version 4.x is unsupported. You must upgrade your firmware files.\n");
            b43_print_fw_helptext(true);
            err = -EOPNOTSUPP;
            break 'error;
        }
        dev.fw.rev = fwrev;
        dev.fw.patch = fwpatch;
        // This port knows the layout of microcode 784 only (fw_layout.rs).
        dev.fw_layout = match b43_fw_layout_get(fwrev) {
            Some(layout) => layout,
            None => {
                hw_err!("Firmware {} unknown: no layout for it\n", fwrev);
                err = -EOPNOTSUPP;
                break 'error;
            }
        };
        if dev.fw_layout.unknown {
            hw_warn!(
                "Firmware {} unknown: headers assumed, no AP, mesh or IBSS, no MAC config block, no CTS around the calibration\n",
                dev.fw.rev
            );
        }
        warn_on(dev.fw.opensource != (fwdate == 0xFFFF));

        dev.qos_enabled = dev.queues > 1;
        // Default to firmware/hardware crypto acceleration.
        dev.hwcrypto_enabled = true;

        if dev.fw.opensource {
            // Patchlevel info is encoded in the "time" field.
            dev.fw.patch = fwtime;
            hw_info!("Loading OpenSource firmware version {}.{}\n", dev.fw.rev, dev.fw.patch);

            let fwcapa = b43_fwcapa_read(dev);
            if fwcapa as u32 & B43_FWCAPA_HWCRYPTO == 0 || dev.fw.pcm_request_failed {
                hw_info!("Hardware crypto acceleration not supported by firmware\n");
                // Disable hardware crypto and fall back to software crypto.
                dev.hwcrypto_enabled = false;
            }
            // adding QoS support should use an offline discovery mechanism
            if warn_on(fwcapa as u32 & B43_FWCAPA_QOS != 0) {
                hw_warn!("QoS in OpenFW not supported\n");
            }
        } else {
            hw_info!(
                "Loading firmware version {}.{} (20{:02}-{:02}-{:02} {:02}:{:02}:{:02})\n",
                fwrev,
                fwpatch,
                (fwdate >> 12) & 0xF,
                (fwdate >> 8) & 0xF,
                fwdate & 0xFF,
                (fwtime >> 11) & 0x1F,
                (fwtime >> 5) & 0x3F,
                fwtime & 0x1F
            );
            if dev.fw.pcm_request_failed {
                hw_warn!("No \"pcm5.fw\" firmware file found. Hardware accelerated cryptography is disabled.\n");
                b43_print_fw_helptext(false);
            }
        }

        if dev.fw_layout.deprecated {
            hw_warn!("You are using an old firmware image. Support for old firmware will be removed soon (official deadline was July 2008).\n");
            b43_print_fw_helptext(false);
        }

        return 0;
    }

    // Stop the microcode PSM.
    b43_macctl_maskset(dev, !B43_MACCTL_PSM_RUN, B43_MACCTL_PSM_JMP0);

    err
}

/// C: fw.c:592 — `count` `struct b43_iv` entries in `ivals`, the file's data
/// after its header (`array_size` is its length).
pub fn b43_write_initvals(dev: &mut Dev, ivals: &[u8], count: usize) -> i32 {
    let mut array_size: usize = ivals.len();
    let mut pos: usize = 0;

    'err_format: {
        for _ in 0..count {
            if array_size < 2 {
                break 'err_format;
            }
            array_size -= 2;
            let mut offset: u16 = u16::from_be_bytes([ivals[pos], ivals[pos + 1]]);
            let bit32 = offset as u32 & B43_IV_32BIT != 0;
            offset &= B43_IV_OFFSET_MASK as u16;
            if offset >= 0x1000 {
                break 'err_format;
            }
            if bit32 {
                if array_size < 4 {
                    break 'err_format;
                }
                array_size -= 4;
                let value = u32::from_be_bytes([ivals[pos + 2], ivals[pos + 3], ivals[pos + 4], ivals[pos + 5]]);
                b43_write32(dev, offset, value);
                pos += 2 + 4;
            } else {
                if array_size < 2 {
                    break 'err_format;
                }
                array_size -= 2;
                let value = u16::from_be_bytes([ivals[pos + 2], ivals[pos + 3]]);
                b43_write16(dev, offset, value);
                pos += 2 + 2;
            }
        }
        if array_size != 0 {
            break 'err_format;
        }

        return 0;
    }

    hw_err!("Initial Values Firmware file-format error.\n");
    b43_print_fw_helptext(true);

    -EPROTO
}

/// C: fw.c:653
pub fn b43_upload_initvals(dev: &mut Dev) -> i32 {
    let file = dev.fw.initvals;
    let count = b43_fw_hdr_size(file) as usize;

    b43_write_initvals(dev, b43_fw_data(file), count)
}

/// C: fw.c:668 — the band's initial values, if there is a file.
pub fn b43_upload_initvals_band(dev: &mut Dev) -> i32 {
    let file = dev.fw.initvals_band;

    if file.is_empty() {
        return 0;
    }
    let count = b43_fw_hdr_size(file) as usize;

    b43_write_initvals(dev, b43_fw_data(file), count)
}
