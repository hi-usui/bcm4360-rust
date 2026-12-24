#!/usr/bin/env python3
"""Exhaustive network test of a test machine's wlan0 (the BCM4360).

Runs from a workstation, here a Mac. The test machine ("guest", the VM the
card is passed through to) is tested over its wlan0 against:
  - the AP/router (IPv4 192.168.0.1, IPv6 link-local default router),
  - a host on the wired LAN (IPv6 only; it also sends raw IPv4
    broadcasts),
  - this Mac, a routed IPv6 peer that pings in: its wired LAN is another
    router's, with its own 192.168.0.0/24, so there is no IPv4 path, and
    its router drops unsolicited traffic towards it,
  - the internet (DNS, HTTPS, Cloudflare speed endpoints, a kernel.org file
    whose hash this Mac takes over its own link).

usage: net-test.py --driver rust|b43next --profile Lumiere-2g|Lumiere [--label L]
                   [--soak-minutes M] [--only test,...] [--skip test,...] [--no-load]

The driver is loaded fresh first (unless --no-load): the Rust driver from
$BCM4360_KO on the guest, b43-next with modprobe. The env test fails if the
module loaded is not that file. Results are written to $BCM4360_RESULTS
(default ./results) as net-test-<label>-<UTC time>.{json,txt}.

The wowlan test runs only when --only names it: it suspends the guest,
which must have WoWLAN on (nmcli connection modify <profile>
802-11-wireless.wake-on-wlan magic), checks that it sleeps through idle
traffic and another address's magic packet, and wakes it with its own,
sent from the host as etherwake does. After the wake it brings <profile>
back up if NetworkManager connected elsewhere.

The machines are reached with ssh commands from the environment:
  BCM4360_GUEST_SSH  the test machine (default: ssh bcm4360-archlinux)
  BCM4360_HOST_SSH   the wired IPv6 peer, with root (default:
                     ssh -o BatchMode=yes -o ConnectTimeout=10 bcm4360-host)
  BCM4360_MAC_IF     the workstation's wired interface (default: en3)
  BCM4360_KO         the Rust module on the guest (default:
                     ~/bcm4360/bcm4360.ko, tools/guest-build.sh's build;
                     '$(modinfo -n bcm4360)' for the one make install put)
  BCM4360_WAKE_CMD   run on the host to wake the guest if the wowlan test
                     could not (default: virsh send-key archlinux KEY_LEFTSHIFT)
"""
import argparse
import datetime
import json
import os
import re
import shlex
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
RESULTS = Path(os.environ.get('BCM4360_RESULTS', 'results'))
GUEST = shlex.split(os.environ.get('BCM4360_GUEST_SSH', 'ssh bcm4360-archlinux'))
HOST = shlex.split(os.environ.get('BCM4360_HOST_SSH',
                                  'ssh -o BatchMode=yes -o ConnectTimeout=10 bcm4360-host'))
TOOL = HERE / 'nettool.py'
REMOTE_TOOL = '/tmp/bcm4360-nettool.py'
GW4 = '192.168.0.1'
MAC_IF = os.environ.get('BCM4360_MAC_IF', 'en3')
RUST_KO = os.environ.get('BCM4360_KO', '~/bcm4360/bcm4360.ko')
WAKE_CMD = os.environ.get('BCM4360_WAKE_CMD', 'virsh send-key archlinux KEY_LEFTSHIFT')
# An immutable file for the IPv4 integrity check (about 61 MB).
INTEGRITY_URL = 'https://cdn.kernel.org/pub/linux/kernel/v3.x/linux-3.0.tar.xz'


def run(cmd, timeout=120, check=False, input=None):
    p = subprocess.run(cmd, text=True, input=input, stdout=subprocess.PIPE,
                       stderr=subprocess.STDOUT, timeout=timeout)
    if check and p.returncode:
        raise RuntimeError(f'failed ({p.returncode}): {cmd[-1] if cmd else cmd}\n{p.stdout[-2000:]}')
    return p.stdout


def guest(s, timeout=120, check=False):
    return run(GUEST + [s], timeout, check)


def host(s, timeout=120, check=False):
    return run(HOST + [s], timeout, check)


def local(s, timeout=120, check=False):
    return run(['sh', '-c', s], timeout, check)


def guest_up():
    """Whether the guest answers ssh (it does not while it sleeps)."""
    try:
        p = subprocess.run(GUEST[:1] + ['-o', 'ConnectTimeout=8'] + GUEST[1:] + ['true'],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=30)
    except subprocess.TimeoutExpired:
        return False
    return p.returncode == 0


def ping_stats(out):
    r = {}
    m = re.search(r'(\d+) packets transmitted, (\d+) (?:packets )?received(?:, \+(\d+) duplicates)?', out)
    if m:
        r['sent'], r['received'] = int(m.group(1)), int(m.group(2))
        r['duplicates'] = int(m.group(3) or 0)
        r['loss_pct'] = round((r['sent'] - r['received']) * 100 / r['sent'], 2) if r['sent'] else None
    m = re.search(r'(?:rtt|round-trip) min/avg/max/(?:mdev|stddev|std-dev) = ([\d.]+)/([\d.]+)/([\d.]+)/([\d.]+)', out)
    if m:
        r['rtt_ms'] = {'min': float(m.group(1)), 'avg': float(m.group(2)), 'max': float(m.group(3)), 'mdev': float(m.group(4))}
    return r


def last_json(out):
    for line in reversed(out.strip().splitlines()):
        line = line.strip()
        if line.startswith('{'):
            return json.loads(line)
    raise RuntimeError('no JSON result in output:\n' + out[-1500:])


class Server:
    """A nettool server on the host (ssh) or on this Mac."""

    def __init__(self, where, bind):
        if where == 'host':
            run(HOST + [f'cat > {REMOTE_TOOL}'], input=TOOL.read_text(), check=True)
            cmd = HOST + [f'exec python3 -u {REMOTE_TOOL} server --bind {bind} --lifetime 14400']
        else:
            cmd = [sys.executable, '-u', str(TOOL), 'server', '--bind', bind, '--lifetime', '14400']
        # stdin stays open while the server is wanted (nettool.py exits on EOF).
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT, text=True)
        line = self.p.stdout.readline()
        if not line.startswith('READY'):
            raise RuntimeError(f'{where} server failed: {line}')
        self.where = where
        self.port = int(line.split()[1])
        self.pid = int(line.split()[2])
        self.addr = bind

    def stop(self):
        self.p.stdin.close()
        try:
            self.p.wait(5)
        except subprocess.TimeoutExpired:
            self.p.terminate()
        if self.where == 'host':
            # In case the EOF did not get there.
            host(f'kill {self.pid} 2>/dev/null; true')


class Suite:
    def __init__(self, args):
        self.args = args
        self.results = []
        self.started = datetime.datetime.now(datetime.timezone.utc)
        self.label = args.label or f'{args.driver}-{args.profile}'
        stamp = self.started.strftime('%Y%m%dT%H%M%SZ')
        RESULTS.mkdir(parents=True, exist_ok=True)
        self.base = RESULTS / f'net-test-{self.label}-{stamp}'
        self.text = open(f'{self.base}.txt', 'w')

    def log(self, s):
        print(s, flush=True)
        self.text.write(s + '\n')
        self.text.flush()

    def test(self, name, fn, opt_in=False):
        a = self.args
        if (a.only or opt_in) and name not in a.only or name in a.skip:
            return None
        t0 = time.monotonic()
        try:
            ok, summary, data = fn()
        except Exception as e:
            ok, summary, data = False, f'error: {e!r}'[:300], {}
        r = {'name': name, 'ok': ok, 'summary': summary, 'seconds': round(time.monotonic() - t0, 1), 'data': data}
        self.results.append(r)
        self.log(f"{'PASS' if ok else 'FAIL'} {name:26s} {summary}")
        return r

    def finish(self):
        passed = sum(1 for r in self.results if r['ok'])
        self.log(f'\n{passed}/{len(self.results)} passed')
        doc = {'label': self.label, 'driver': self.args.driver, 'profile': self.args.profile,
               'started': self.started.isoformat(), 'results': self.results}
        Path(f'{self.base}.json').write_text(json.dumps(doc, indent=1))
        self.text.close()
        print(f'wrote {self.base}.txt and .json')


# ---------------------------------------------------------------- the driver

def load_driver(driver, profile):
    """Fresh load of the driver under test, then association."""
    load = {'rust': f'sudo insmod {RUST_KO}', 'b43next': 'sudo modprobe b43_next'}[driver]
    out = guest(f'sudo nmcli dev disconnect wlan0 >/dev/null 2>&1; sudo rmmod bcm4360 2>/dev/null; '
                f'sudo rmmod b43_next 2>/dev/null; sleep 1; {load} && sleep 4 && '
                f'timeout 60 sudo nmcli con up {profile}', timeout=120)
    return 'successfully activated' in out, out


def associated(profile):
    out = guest('nmcli -t -f DEVICE,STATE,CONNECTION dev | grep ^wlan0:')
    return f'wlan0:connected:{profile}' in out


def wait_connected(profile, seconds=60):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if associated(profile):
            return True
        time.sleep(1)
    return False


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--driver', choices=('rust', 'b43next'), required=True)
    ap.add_argument('--profile', required=True)
    ap.add_argument('--label')
    ap.add_argument('--soak-minutes', type=float, default=5)
    ap.add_argument('--only', type=lambda s: s.split(','), default=[])
    ap.add_argument('--skip', type=lambda s: s.split(','), default=[])
    ap.add_argument('--no-load', action='store_true')
    args = ap.parse_args()
    S = Suite(args)
    S.log(f'net-test {S.label} started {S.started.isoformat()}')

    if not args.no_load:
        ok, out = load_driver(args.driver, args.profile)
        if not ok:
            S.log('could not load and associate:\n' + out)
            S.finish()
            return 1
    if not wait_connected(args.profile):
        S.log('wlan0 is not connected')
        S.finish()
        return 1
    guest('sudo dmesg -C')
    run(GUEST + [f'cat > {REMOTE_TOOL}'], input=TOOL.read_text(), check=True)
    gtool = f'sudo python3 {REMOTE_TOOL}'

    # addresses
    g6 = guest("ip -6 -o addr show dev wlan0 scope global | grep -v temporary | awk '{print $4}' | cut -d/ -f1 | head -1").strip()
    g4 = guest("ip -4 -o addr show dev wlan0 | awk '{print $4}' | cut -d/ -f1 | head -1").strip()
    r6 = guest("ip -6 route show default dev wlan0 | awk '{print $3; exit}'").strip()
    h6 = host("ip -6 -o addr show dev enp6s0 scope global | grep -v temporary | awk '{print $4}' | cut -d/ -f1 | head -1").strip()
    m6 = local(f"ifconfig {MAC_IF} | awk '/inet6 2/ && !/temporary/ && !/deprecated/ {{print $2; exit}}'").strip()
    S.log(f'guest {g4} {g6}, router {GW4} {r6}, host {h6}, mac (routed) {m6}')
    hs = Server('host', h6)

    def station():
        out = guest('iw dev wlan0 station dump')
        keys = {'tx retries': 'tx_retries', 'tx failed': 'tx_failed', 'rx drop misc': 'rx_drop_misc',
                'beacon loss': 'beacon_loss', 'tx packets': 'tx_packets', 'rx packets': 'rx_packets'}
        st = {}
        for line in out.splitlines():
            k, _, v = line.strip().partition(':')
            if k in keys:
                st[keys[k]] = int(v.split()[0])
        return st

    # An offered UDP load beyond what the band carries.
    overload = 400 if guest('iw dev wlan0 link').find('freq: 5') >= 0 else 60

    try:
        st0 = station()

        def t_env():
            name, ko = {'rust': ('bcm4360', RUST_KO), 'b43next': ('b43_next', '$(modinfo -n b43_next)')}[args.driver]
            d = {
                'kernel': guest('uname -r').strip(),
                'driver': guest('basename $(readlink -f /sys/class/net/wlan0/device/driver)').strip(),
                'module_file': guest(f'readlink -f {ko}').strip(),
                'module_sha256': guest(f'sha256sum {ko}').split()[0],
                'link': guest('iw dev wlan0 link'),
                'info': guest('iw dev wlan0 info'),
                'reg': guest('iw reg get | head -3'),
                'station': st0,
            }
            freq = re.search(r'freq: ([\d.]+)', d['link'])
            rate = re.search(r'tx bitrate: ([^\n]+)', d['link'])
            sig = re.search(r'signal: (-?\d+) dBm', d['link'])
            # The GNU build ID, after its note's 16-byte header (srcversion
            # does not follow a Rust module's sources).
            loaded = guest(f"sudo od -An -tx1 -v /sys/module/{name}/notes/.note.gnu.build-id | tr -d ' \\n'").strip()[32:]
            d['build_id'] = guest(f"readelf -n {ko} | sed -n 's/.*Build ID: //p'").strip()
            if not loaded or loaded != d['build_id']:
                return False, f"the {name} loaded is not {d['module_file']}", d
            return True, f"{d['driver']} {freq and freq.group(1)} MHz, signal {sig and sig.group(1)} dBm, tx {rate and rate.group(1)}", d
        S.test('env', t_env)

        def ping_test(cmd, max_loss=5.0, where=guest, timeout=300):
            out = where(cmd, timeout=timeout)
            st = ping_stats(out)
            if 'loss_pct' not in st:
                return False, 'no ping summary: ' + out[-200:], {'out': out[-2000:]}
            rtt = st.get('rtt_ms', {})
            ok = st['loss_pct'] <= max_loss
            return ok, f"loss {st['loss_pct']}% ({st['received']}/{st['sent']}), dup {st['duplicates']}, rtt avg {rtt.get('avg')} max {rtt.get('max')} ms", st

        S.test('ping_gw_v4', lambda: ping_test(f'sudo ping -I wlan0 -c 500 -i 0.02 -q {GW4}'))

        def t_sizes():
            d, bad = {}, []
            for s, df in [(0, True), (100, True), (500, True), (1000, True), (1472, True),
                          (3000, False), (8000, False), (20000, False)]:
                out = guest(f"sudo ping -I wlan0 -c 20 -i 0.05 -W 2 -q -M {'do' if df else 'dont'} -s {s} {GW4}", timeout=60)
                st = ping_stats(out)
                d[s] = st
                if st.get('received', 0) < 16:
                    bad.append(s)
            summ = 'sizes ' + ' '.join(f"{s}:{d[s].get('received', 0)}/20" for s in d)
            return not bad, summ, d
        S.test('ping_sizes_v4', t_sizes)
        S.test('ping_flood_v4', lambda: ping_test(f'sudo ping -I wlan0 -f -c 5000 -s 512 -q {GW4}'))
        S.test('ping_router_v6', lambda: ping_test(f'ping -6 -I wlan0 -c 200 -i 0.05 -q {r6}%wlan0'))
        S.test('ping_host_v6', lambda: ping_test(f'ping -6 -I wlan0 -c 200 -i 0.05 -q {h6}'))

        def t_inbound_host():
            host(f'ip -6 neigh flush dev enp6s0 to {g6}')
            return ping_test(f'ping -6 -c 30 -i 0.2 -q {g6}', max_loss=10, where=host)
        S.test('inbound_host_v6', t_inbound_host)

        # Through the ISP; the other way the Mac's router drops unsolicited
        # echo requests.
        S.test('inbound_mac_routed_v6', lambda: ping_test(f'ping6 -c 50 -i 0.2 {g6}', max_loss=10, where=local))

        def t_mcast_v6():
            # Group-addressed data: the guest answers an all-nodes echo.
            out = host('ping -6 -c 10 -i 0.5 -W 1 ff02::1%enp6s0', timeout=60)
            ll = guest("ip -6 -o addr show dev wlan0 scope link | awk '{print $4}' | cut -d/ -f1").strip()
            n = sum(1 for line in out.splitlines() if ll and ll in line)
            return n >= 8, f'{n}/10 all-nodes echoes answered by {ll}', {'replies': n}
        S.test('multicast_rx_v6', t_mcast_v6)

        def t_bcast_v4():
            # A UDP broadcast from the host, which has no IPv4 address: a raw
            # frame from 0.0.0.0 to 255.255.255.255, as a DHCP client sends.
            port = 47811
            prog = ("import socket,time;s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);"
                    "s.setsockopt(socket.SOL_SOCKET,25,b'wlan0');"
                    f"s.bind(('0.0.0.0',{port}));s.settimeout(1);n=0;e=time.time()+12\n"
                    "while time.time()<e:\n try:\n  s.recv(100);n+=1\n except OSError: pass\nprint(n)")
            res = {}
            t = threading.Thread(target=lambda: res.update(out=guest(f'sudo python3 -c {shlex.quote(prog)}', timeout=60)))
            t.start()
            time.sleep(2)
            bprog = f'''
import socket,struct,time
def csum(b):
    s=sum(struct.unpack('!10H',b));s=(s>>16)+(s&0xffff);s+=s>>16;return ~s&0xffff
pl=b'bcm4360-broadcast'
udp=struct.pack('!HHHH',{port},{port},8+len(pl),0)+pl
ip=struct.pack('!BBHHHBBH4s4s',0x45,0,20+len(udp),0,0,64,17,0,bytes(4),b'\\xff'*4)
ip=ip[:10]+struct.pack('!H',csum(ip))+ip[12:]
src=bytes.fromhex(open('/sys/class/net/enp6s0/address').read().strip().replace(':',''))
s=socket.socket(socket.AF_PACKET,socket.SOCK_RAW);s.bind(('enp6s0',0))
for i in range(20):
    s.send(b'\\xff'*6+src+b'\\x08\\x00'+ip+udp);time.sleep(0.2)
'''
            host(f'python3 -c {shlex.quote(bprog)}')
            t.join()
            n = int(res.get('out', '0').strip().splitlines()[-1] or 0)
            return n >= 16, f'{n}/20 broadcast datagrams received', {'received': n}
        S.test('broadcast_rx_v4', t_bcast_v4)

        def t_dns():
            prog = r'''
import socket,struct,sys,random,json
def q(server,name,qtype):
    fam=socket.AF_INET6 if ':' in server else socket.AF_INET
    s=socket.socket(fam,socket.SOCK_DGRAM);s.setsockopt(socket.SOL_SOCKET,25,b'wlan0');s.settimeout(3)
    i=random.randrange(65536);pkt=struct.pack('!HHHHHH',i,0x100,1,0,0,0)
    pkt+=b''.join(bytes([len(p)])+p.encode() for p in name.split('.'))+b'\0'+struct.pack('!HH',qtype,1)
    for _ in range(2):
        try:
            s.sendto(pkt,(server,53));d=s.recv(4096)
            if struct.unpack('!H',d[:2])[0]==i: return struct.unpack('!H',d[6:8])[0]
        except OSError: pass
    return -1
r={}
for srv in sys.argv[1:]:
    for n in ('google.com','archlinux.org','cloudflare.com'):
        for t,qt in (('A',1),('AAAA',28)):
            r[f'{srv} {n} {t}']=q(srv,n,qt)
print(json.dumps(r))'''
            out = guest(f'sudo python3 -c {shlex.quote(prog)} {GW4} 1.1.1.1 2606:4700:4700::1111', timeout=120)
            d = last_json(out)
            answered = sum(1 for v in d.values() if v > 0)
            return answered == len(d), f'{answered}/{len(d)} queries answered (3 servers incl. IPv6, A and AAAA)', d
        S.test('dns', t_dns)

        def t_https(fam):
            d, ok = {}, True
            for url in ('https://www.google.com/', 'https://archlinux.org/', 'https://www.cloudflare.com/'):
                out = guest(f'curl -{fam} -s --interface wlan0 -o /dev/null --max-time 20 -w "%{{http_code}} %{{time_total}}" {url}', timeout=40)
                code, _, secs = out.strip().partition(' ')
                d[url] = {'code': code, 'seconds': secs}
                ok &= code[:1] in '23'
            return ok, ' '.join(f"{u.split('/')[2]}={v['code']}/{v['seconds']}s" for u, v in d.items()), d
        S.test('https_v4', lambda: t_https(4))
        S.test('https_v6', lambda: t_https(6))

        def tcp(server, direction, seconds=15, streams=1, min_mbps=1.0):
            out = guest(f'{gtool} tcp --server {server.addr} --port {server.port} --dir {direction} '
                        f'--seconds {seconds} --streams {streams} --dev wlan0', timeout=seconds + 120)
            d = last_json(out)
            ps = d.get('per_second_mbps') or [0]
            stalls = sum(1 for x in ps if x < 0.1)
            ok = not d['errors'] and d['mbps'] >= min_mbps
            return ok, f"{d['mbps']} Mbit/s ({streams} stream{'s' * (streams > 1)}), per-second min {min(ps)} max {max(ps)}, stalled seconds {stalls}", d
        S.test('tcp_down_host_v6', lambda: tcp(hs, 'down'))
        S.test('tcp_up_host_v6', lambda: tcp(hs, 'up'))
        S.test('tcp_down_host_v6_x4', lambda: tcp(hs, 'down', streams=4))
        S.test('tcp_up_host_v6_x4', lambda: tcp(hs, 'up', streams=4))

        def t_bidir():
            res = {}
            th = [threading.Thread(target=lambda k=k: res.update({k: tcp(hs, k)})) for k in ('down', 'up')]
            for t in th:
                t.start()
            for t in th:
                t.join()
            ok = all(r[0] for r in res.values())
            return ok, f"down {res['down'][2].get('mbps')} + up {res['up'][2].get('mbps')} Mbit/s", {k: v[2] for k, v in res.items()}
        S.test('tcp_bidir_host_v6', t_bidir)

        def udp(direction, mbps, size=1200, seconds=8, max_loss=5.0):
            out = guest(f'{gtool} udp --server {hs.addr} --port {hs.port} --dir {direction} --mbps {mbps} '
                        f'--size {size} --seconds {seconds} --dev wlan0', timeout=seconds + 90)
            d = last_json(out)
            ok = d['loss_pct'] is not None and d['loss_pct'] <= max_loss
            return ok, (f"{mbps} Mbit/s offered, {d['mbps_received']} received, loss {d['loss_pct']}%, "
                        f"reordered {d['reordered']}, dup {d['duplicates']}, jitter {d['jitter_ms']} ms"), d
        for direction in ('up', 'down'):
            for rate in (5, 15):
                S.test(f'udp_{direction}_{rate}', lambda d=direction, r=rate: udp(d, r))
            # beyond the link's capacity: how it degrades, not pass/fail on loss
            S.test(f'udp_{direction}_overload', lambda d=direction: (lambda r: (True,) + r[1:])(udp(d, overload, max_loss=100)))
            S.test(f'udp_{direction}_small', lambda d=direction: udp(d, 1.6, size=100))

        def verify(server, direction, nbytes=48 << 20):
            out = guest(f'{gtool} verify --server {server.addr} --port {server.port} --dir {direction} '
                        f'--bytes {nbytes} --dev wlan0', timeout=900)
            d = last_json(out)
            return d['ok'], f"{d['bytes']} bytes, {d['bad_bytes']} corrupt", d
        S.test('integrity_down_v6', lambda: verify(hs, 'down'))
        S.test('integrity_up_v6', lambda: verify(hs, 'up'))

        def t_integrity_internet():
            want = local(f'curl -s --max-time 300 {INTEGRITY_URL} | shasum -a 256', timeout=320).split()[0]
            out = guest(f'curl -4 -s --interface wlan0 --max-time 300 -w "%{{size_download}} %{{time_total}}\\n" '
                        f'-o /tmp/integrity.bin {INTEGRITY_URL}; sha256sum /tmp/integrity.bin; rm -f /tmp/integrity.bin', timeout=330)
            size, secs = out.split()[:2]
            got = out.split()[2]
            mbps = int(size) * 8 / float(secs) / 1e6
            return got == want, f'{size} bytes over IPv4 at {mbps:.1f} Mbit/s, sha256 {"matches" if got == want else "DIFFERS"}', {
                'url': INTEGRITY_URL, 'want': want, 'got': got, 'bytes': int(size), 'seconds': float(secs)}
        S.test('integrity_internet_v4', t_integrity_internet)

        def t_internet():
            down = guest('curl -s --interface wlan0 -o /dev/null --max-time 90 -w "%{http_code} %{size_download} %{time_total}" '
                         '"https://speed.cloudflare.com/__down?bytes=30000000"', timeout=120).split()
            up = guest('head -c 8000000 /dev/urandom > /tmp/up.bin; curl -s --interface wlan0 -o /dev/null --max-time 90 '
                       '-w "%{http_code} %{size_upload} %{time_total}" --data-binary @/tmp/up.bin https://speed.cloudflare.com/__up; rm -f /tmp/up.bin', timeout=120).split()
            d = {'down': down, 'up': up}
            ok = down[:1] == ['200'] and up[:1] == ['200'] and int(down[1]) == 30000000
            dm = int(down[1]) * 8 / float(down[2]) / 1e6
            um = int(up[1]) * 8 / float(up[2]) / 1e6
            return ok, f'down {dm:.1f} Mbit/s, up {um:.1f} Mbit/s', d
        S.test('internet', t_internet)

        def t_scan_load():
            res = {}
            t = threading.Thread(target=lambda: res.update(r=tcp(hs, 'down', seconds=30)))
            t.start()
            time.sleep(6)
            scan = guest('sudo iw dev wlan0 scan 2>&1 | grep -c "^BSS"', timeout=60).strip()
            t.join()
            ok, summ, d = res['r']
            still = associated(args.profile)
            return ok and still, f'scan found {scan} BSSs during the transfer; {summ}; associated after: {still}', {'scan_bss': scan, 'tcp': d}
        S.test('scan_under_load', t_scan_load)

        def t_reconnect():
            times = []
            for _ in range(5):
                guest(f'sudo nmcli con down {args.profile}', timeout=60)
                t0 = time.monotonic()
                out = guest(f'timeout 60 sudo nmcli con up {args.profile}', timeout=90)
                if 'successfully activated' not in out:
                    return False, 'activation failed: ' + out[-200:], {'times': times}
                st = ping_stats(guest(f'ping -I wlan0 -c 3 -i 0.3 -W 2 -q {GW4}'))
                if st.get('received', 0) < 1:
                    return False, 'no ping after reconnect', {'times': times}
                times.append(round(time.monotonic() - t0, 2))
            return True, f'5/5 reconnects, seconds to connected: {times}', {'times': times}
        S.test('reconnect_cycles', t_reconnect)

        def t_reload():
            times = []
            for _ in range(3):
                t0 = time.monotonic()
                ok, out = load_driver(args.driver, args.profile)
                if not ok:
                    return False, 'reload failed: ' + out[-200:], {'times': times}
                st = ping_stats(guest(f'ping -I wlan0 -c 5 -i 0.3 -W 2 -q {GW4}'))
                if st.get('received', 0) < 3:
                    return False, 'no ping after reload', {'times': times}
                times.append(round(time.monotonic() - t0, 2))
            return True, f'3/3 driver reloads, seconds to connected: {times}', {'times': times}
        S.test('reload_cycles', t_reload)

        def t_soak():
            secs = int(args.soak_minutes * 60)
            res = {}
            th = [threading.Thread(target=lambda: res.update(tcp=tcp(hs, 'down', seconds=secs))),
                  threading.Thread(target=lambda: res.update(ping=ping_test(f'ping -I wlan0 -c {secs * 5} -i 0.2 -q {GW4}',
                                                                            timeout=secs + 120)))]
            for t in th:
                t.start()
            for t in th:
                t.join()
            ok = res['tcp'][0] and res['ping'][0]
            return ok, f"{args.soak_minutes} min: tcp {res['tcp'][1]}; ping {res['ping'][1]}", {k: v[2] for k, v in res.items()}
        S.test('soak', t_soak)

        def t_wowlan():
            phy = guest('cat /sys/class/net/wlan0/phy80211/name').strip()
            if 'magic packet' not in guest(f'iw phy {phy} wowlan show'):
                return False, 'WoWLAN with magic packets is not on', {}
            mac = guest('cat /sys/class/net/wlan0/address').strip()

            def magic(addr):
                prog = (f"import socket;s=socket.socket(socket.AF_PACKET,socket.SOCK_RAW);s.bind(('enp6s0',0));"
                        f"s.send(bytes.fromhex('{mac.replace(':', '')}')+s.getsockname()[4]+b'\\x08\\x42'"
                        f"+b'\\xff'*6+bytes.fromhex('{addr.replace(':', '')}')*16)")
                host(f'python3 -c {shlex.quote(prog)}', check=True)

            since = guest('date +%s').strip()
            guest('sudo systemd-run --collect -q --on-active=2 systemctl suspend')
            end = time.monotonic() + 60
            while guest_up():
                if time.monotonic() > end:
                    return False, 'did not suspend', {}
                time.sleep(2)
            time.sleep(60)
            if guest_up():
                return False, 'woke up without a magic packet', {}
            magic('02:00:00:00:00:01')
            time.sleep(15)
            if guest_up():
                return False, "woke up on another address's magic packet", {}
            magic(mac)
            t0 = time.monotonic()
            while not guest_up():
                if time.monotonic() - t0 > 60:
                    host(WAKE_CMD)
                    return False, 'no wakeup on its magic packet', {}
            woke = round(time.monotonic() - t0, 1)
            reason = 'WoWLAN: woken by a magic packet' in guest(f'journalctl -b -k -o cat --since @{since}')
            # NetworkManager takes Wake-on-LAN devices down after a wake and
            # auto-connects, not necessarily to this profile.
            back = wait_connected(args.profile, 30)
            if not back:
                guest(f'timeout 60 sudo nmcli con up {args.profile}', timeout=90)
                back = wait_connected(args.profile, 30)
            st = ping_stats(guest(f'ping -I wlan0 -c 5 -i 0.3 -W 2 -q {GW4}'))
            ok = reason and back and st.get('received', 0) >= 3
            return ok, (f"asleep through 60 s of traffic and another address's magic packet; ssh back {woke} s after "
                        f"its own; reason logged: {reason}; reconnected: {back}"), {'ssh_seconds': woke, 'ping': st}
        S.test('wowlan', t_wowlan, opt_in=True)

        def t_kernel():
            # The audit records of sudo name pam_faillock: not the kernel's.
            out = guest('sudo dmesg | grep -v " audit: "')
            pats = r'WARNING|BUG|Oops|Call Trace|general protection|DMA error|watchdog|Out of order|TX suppressed|PHY TX error|timed out|stuck|fail'
            hits = [line for line in out.splitlines() if re.search(pats, line)]
            return not hits, f'{len(hits)} kernel log lines of concern', {'hits': hits[:50]}
        S.test('kernel_log', t_kernel)

        st1 = station()
        S.log(f'station counters before {st0} after {st1}')
    finally:
        hs.stop()
        host(f'rm -f {REMOTE_TOOL}')
        guest(f'rm -f {REMOTE_TOOL}')
    S.finish()
    return 0


if __name__ == '__main__':
    sys.exit(main())
