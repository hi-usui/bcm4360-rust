#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0
"""Extracts the BCM4360's wake-on-WLAN microcode from Broadcom's Windows
driver, as b43-fwcutter does the normal microcode from wl: four files in
b43's format, for wake on WLAN in suspend to RAM (docs/wake-microcode.md).

usage: tools/wake-firmware.py [-o DIR] [bcmwl63a.sys | driver.cab]

Without a file, downloads the driver (7.77.119.0, 4.8 MB) from the
Microsoft Update Catalog. A .cab is unpacked with bsdtar or cabextract.
The files go to DIR, firmware/b43 by default, where `make install` takes
them from.
"""
import argparse
import hashlib
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import urllib.request

CAB_URL = ('https://catalog.s.download.windowsupdate.com/c/msdownload/update/driver/drvs/2020/07/'
           '361eb363-881c-4e99-b6c3-59d542ca81c5_b518765687ee78577b86b8c69cbf6ef90a0be977.cab')
CAB_SHA256 = 'c02e859ac4d63ad46429b9a7d5be130549e8ba5aa36a5a9e2929f50d885bbb4b'
SYS_NAME = 'bcmwl63a.sys'
SYS_SHA256 = 'da11849970054773cdeffbf4de4bc396e41c1833b68c5e3addbf706711e08c62'

# (file, kind, offset in bcmwl63a.sys, program bytes for microcode, sha256)
FILES = [
    ('ucode42_wowl.fw', 'u', 0x68ef10, 37520,
     '18887e409775fe4d0cce8697cc9c39a23fd347466e9f54859e3c4c8f37ba7845'),
    ('ucode42_aeswake.fw', 'u', 0x5f7310, 37864,
     'e2c788d88149493e1edc23233813ba97939528ae96529c9214c82fae0203d889'),
    ('wakeac1initvals42.fw', 'i', 0x68ddb0, None,
     'bd76a3c60fd591a1e87e546a8423ab83f04816415419d2beaccbc52a3ed855b0'),
    ('wakeac1bsinitvals42.fw', 'i', 0x63efe0, None,
     'e28d04c412f1b4b121f47ad4489dc6d5d4a18ce5098354c4918ba20d9f429664'),
]


def sha256(b):
    return hashlib.sha256(b).hexdigest()


def b43_file(kind, size, data):
    """b43's `struct b43_fw_header`: type, version 1, two pad bytes,
    big-endian size, then the data."""
    return kind.encode() + b'\x01\x00\x00' + struct.pack('>I', size) + data


def ucode(drv, off, size):
    """Little-endian microcode words, big endian in b43's files."""
    n = size // 4
    words = struct.unpack_from(f'<{n}I', drv, off)
    return b43_file('u', size, struct.pack(f'>{n}I', *words))


def initvals(drv, off):
    """`{u16 offset, u16 size, u32 value}` entries up to offset 0xffff, as
    b43's `struct b43_iv`: the offset, with bit 15 for a 32-bit value."""
    out, n = [], 0
    while True:
        reg, size, value = struct.unpack_from('<HHI', drv, off + 8 * n)
        if reg == 0xffff:
            break
        if size == 4:
            out.append(struct.pack('>HI', reg | 0x8000, value))
        elif size == 2:
            out.append(struct.pack('>HH', reg, value))
        else:
            sys.exit(f'unexpected initial value size {size} at {off + 8 * n:#x}')
        n += 1
    return b43_file('i', n, b''.join(out))


def unpack_cab(cab):
    for cmd in (['bsdtar', '-xOf', cab, SYS_NAME], ['cabextract', '-q', '-p', '-F', SYS_NAME, cab]):
        if shutil.which(cmd[0]):
            return subprocess.run(cmd, check=True, stdout=subprocess.PIPE).stdout
    sys.exit('bsdtar (libarchive) or cabextract is needed to unpack the .cab')


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    ap.add_argument('source', nargs='?', help='bcmwl63a.sys or the driver .cab (default: download)')
    ap.add_argument('-o', '--out', default=os.path.join(root, 'firmware', 'b43'))
    a = ap.parse_args()

    with tempfile.TemporaryDirectory() as tmp:
        src = a.source
        if src is None:
            src = os.path.join(tmp, 'driver.cab')
            print(f'downloading {CAB_URL}')
            urllib.request.urlretrieve(CAB_URL, src)
        data = open(src, 'rb').read()
        if not src.lower().endswith('.sys'):
            if sha256(data) != CAB_SHA256:
                sys.exit(f'{src}: not the 7.77.119.0 driver package (sha256 {sha256(data)})')
            data = unpack_cab(src)
    if sha256(data) != SYS_SHA256:
        sys.exit(f'{SYS_NAME}: not 7.77.119.0 (sha256 {sha256(data)}); its firmware offsets are unknown')

    os.makedirs(a.out, exist_ok=True)
    for name, kind, off, size, want in FILES:
        fw = ucode(data, off, size) if kind == 'u' else initvals(data, off)
        if sha256(fw) != want:
            sys.exit(f'{name}: sha256 {sha256(fw)}, expected {want}')
        with open(os.path.join(a.out, name), 'wb') as f:
            f.write(fw)
        print(f'{os.path.join(a.out, name)} ({len(fw)} bytes)')


if __name__ == '__main__':
    main()
