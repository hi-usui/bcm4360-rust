#!/usr/bin/env python3
"""Traffic endpoints for net-test.py: TCP throughput, TCP data integrity and
paced UDP (loss, reordering, duplicates, jitter). Dependency-free; the same
file runs on the guest, the Mac and the wired host.

  nettool.py server --bind ADDR [--port N]          (prints "READY <port> <pid>")
  nettool.py tcp --server ADDR --port N --dir up|down [--seconds S] [--streams K]
  nettool.py verify --server ADDR --port N --dir up|down --bytes N
  nettool.py udp --server ADDR --port N --dir up|down --mbps R [--size B] [--seconds S]

"up" is client to server. Client options: --bind ADDR (source address),
--dev IFACE (SO_BINDTODEVICE, needs root). Every client prints one JSON
result line.
"""
import argparse
import hashlib
import json
import os
import random
import select
import socket
import struct
import sys
import threading
import time

CHUNK = 64 * 1024
UDP_HDR = struct.Struct('!QQ')  # sequence, send time (ns)
SO_BINDTODEVICE = 25


def family(addr):
    return socket.AF_INET6 if ':' in addr else socket.AF_INET


def sock(addr, kind, bind=None, dev=None):
    s = socket.socket(family(addr), kind)
    if dev:
        s.setsockopt(socket.SOL_SOCKET, SO_BINDTODEVICE, dev.encode())
    if bind:
        s.bind((bind, 0))
    return s


def send_line(conn, obj):
    conn.sendall((json.dumps(obj) + '\n').encode())


def recv_line(conn):
    data = b''
    while not data.endswith(b'\n'):
        b = conn.recv(1)
        if not b:
            raise ConnectionError('connection closed before a full line')
        data += b
    return json.loads(data)


def stream(seed):
    """The deterministic byte stream of `verify`, in CHUNK pieces."""
    rng = random.Random(seed)
    while True:
        yield rng.randbytes(CHUNK)


class Checker:
    """Compares received bytes with the stream of a seed."""

    def __init__(self, seed):
        self.gen = stream(seed)
        self.expect = b''
        self.got = self.bad = 0
        self.first_bad = None

    def feed(self, d):
        while len(self.expect) < len(d):
            self.expect += next(self.gen)
        if d != self.expect[:len(d)]:
            for i, (a, b) in enumerate(zip(d, self.expect)):
                if a != b:
                    self.bad += 1
                    if self.first_bad is None:
                        self.first_bad = self.got + i
        self.expect = self.expect[len(d):]
        self.got += len(d)

    def result(self):
        return {'bytes': self.got, 'bad_bytes': self.bad, 'first_bad': self.first_bad}


class Meter:
    """Bytes in total and per second."""

    def __init__(self):
        self.lock = threading.Lock()
        self.total = 0
        self.start = time.monotonic()
        self.samples = []
        self.mark = self.start
        self.mark_bytes = 0

    def add(self, n):
        with self.lock:
            self.total += n
            now = time.monotonic()
            while now - self.mark >= 1.0:
                self.samples.append(self.total - self.mark_bytes)
                self.mark += 1.0
                self.mark_bytes = self.total

    def result(self):
        t = time.monotonic() - self.start
        return {'bytes': self.total, 'seconds': round(t, 3),
                'mbps': round(self.total * 8 / t / 1e6, 2) if t else 0,
                'per_second_mbps': [round(b * 8 / 1e6, 2) for b in self.samples]}


# ---------------------------------------------------------------- server

def serve(conn, req):
    op = req['op']
    if op == 'tcp-up':  # the client sends
        m = Meter()
        while True:
            d = conn.recv(CHUNK)
            if not d:
                break
            m.add(len(d))
        send_line(conn, m.result())
    elif op == 'tcp-down':  # the server sends
        buf = os.urandom(CHUNK)
        end = time.monotonic() + req['seconds']
        while time.monotonic() < end:
            conn.sendall(buf)
        conn.shutdown(socket.SHUT_WR)
    elif op == 'verify-up':
        ck = Checker(req['seed'])
        while True:
            d = conn.recv(CHUNK)
            if not d:
                break
            ck.feed(d)
        send_line(conn, ck.result())
    elif op == 'verify-down':
        gen = stream(req['seed'])
        left = req['bytes']
        while left:
            c = next(gen)[:left]
            conn.sendall(c)
            left -= len(c)
        conn.shutdown(socket.SHUT_WR)
    elif op in ('udp-up', 'udp-down'):
        serve_udp(conn, req)


def udp_stats(seqs, delays_ns, sent):
    unique = set(seqs)
    reordered = sum(1 for a, b in zip(seqs, seqs[1:]) if b < a)
    jitter = 0.0
    for a, b in zip(delays_ns, delays_ns[1:]):  # RFC 3550 interarrival jitter
        jitter += (abs(b - a) - jitter) / 16
    lost = max(sent - len(unique), 0)
    # How long after its first copy each duplicate came: a link-layer
    # retransmission comes within a millisecond or so.
    first, gaps = {}, []
    for seq, d in zip(seqs, delays_ns):
        if seq in first:
            gaps.append((d - first[seq]) / 1e6)
        else:
            first[seq] = d
    gaps.sort()
    return {'sent': sent, 'received': len(seqs), 'lost': lost,
            'loss_pct': round(lost * 100 / sent, 3) if sent else None,
            'duplicates': len(seqs) - len(unique), 'reordered': reordered,
            'jitter_ms': round(jitter / 1e6, 3),
            'dup_gap_ms': [round(gaps[int(q * (len(gaps) - 1))], 3) for q in (0, 0.5, 0.9, 1)] if gaps else None}


def udp_receive(u, until):
    seqs, delays = [], []
    while True:
        left = until() - time.monotonic()
        if left <= 0:
            break
        if not select.select([u], [], [], min(left, 0.2))[0]:
            continue
        d = u.recv(65536)
        if len(d) < UDP_HDR.size:
            continue
        seq, ts = UDP_HDR.unpack_from(d)
        seqs.append(seq)
        delays.append(time.time_ns() - ts)
    return seqs, delays


def udp_send(u, dest, mbps, size, seconds):
    pps = mbps * 1e6 / 8 / size
    pad = os.urandom(size - UDP_HDR.size)
    start = time.monotonic()
    sent = 0
    while True:
        now = time.monotonic()
        if now - start >= seconds:
            break
        due = int((now - start) * pps) + 1
        while sent < due:
            try:
                u.sendto(UDP_HDR.pack(sent, time.time_ns()) + pad, dest)
            except OSError:
                pass  # a full socket buffer is a loss, as on the air
            sent += 1
        time.sleep(0.0005)
    return sent


def wait_done(conn, seconds):
    """A receive deadline that ends 1 s after the peer reports it is done."""
    done = {}
    t = threading.Thread(target=lambda: done.update(recv_line(conn)), daemon=True)
    t.start()
    deadline = [time.monotonic() + seconds + 30]

    def until():
        if done and deadline[0] > time.monotonic() + 1:
            deadline[0] = time.monotonic() + 1
        return deadline[0]
    return done, t, until


def serve_udp(conn, req):
    peer = conn.getpeername()[0]
    u = socket.socket(family(peer), socket.SOCK_DGRAM)
    u.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20)
    u.bind((conn.getsockname()[0], 0))
    send_line(conn, {'port': u.getsockname()[1]})
    if req['op'] == 'udp-up':
        done, t, until = wait_done(conn, req['seconds'])
        seqs, delays = udp_receive(u, until)
        t.join(5)
        send_line(conn, udp_stats(seqs, delays, done.get('sent', 0)))
    else:
        sent = udp_send(u, (peer, req['client_port']), req['mbps'], req['size'], req['seconds'])
        send_line(conn, {'sent': sent})
    u.close()


def server(args):
    srv = socket.socket(family(args.bind), socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind((args.bind, args.port))
    srv.listen(16)
    print('READY', srv.getsockname()[1], os.getpid(), flush=True)
    end = time.monotonic() + args.lifetime

    # Started over ssh, the server goes when its stdin closes: ssh's end
    # going away does not stop the remote command by itself.
    def watch_stdin():
        sys.stdin.read()
        os._exit(0)
    threading.Thread(target=watch_stdin, daemon=True).start()

    def handle(c):
        try:
            serve(c, recv_line(c))
        except Exception as e:  # a failed client must not stop the server
            print('client error:', repr(e), file=sys.stderr, flush=True)
        finally:
            c.close()
    while time.monotonic() < end:
        if select.select([srv], [], [], 1)[0]:
            c, _ = srv.accept()
            threading.Thread(target=handle, args=(c,), daemon=True).start()


# ---------------------------------------------------------------- clients

def connect(args, req, timeout):
    c = sock(args.server, socket.SOCK_STREAM, args.bind, args.dev)
    c.settimeout(10)
    c.connect((args.server, args.port))
    c.settimeout(timeout)
    send_line(c, req)
    return c


def tcp(args):
    results = [None] * args.streams
    meter = Meter()

    def one(i):
        try:
            if args.dir == 'up':
                c = connect(args, {'op': 'tcp-up'}, args.seconds + 60)
                buf = os.urandom(CHUNK)
                end = time.monotonic() + args.seconds
                while time.monotonic() < end:
                    c.sendall(buf)
                    meter.add(len(buf))
                c.shutdown(socket.SHUT_WR)
                results[i] = recv_line(c)
            else:
                c = connect(args, {'op': 'tcp-down', 'seconds': args.seconds}, args.seconds + 60)
                n = 0
                while True:
                    d = c.recv(CHUNK)
                    if not d:
                        break
                    n += len(d)
                    meter.add(len(d))
                results[i] = {'bytes': n}
            c.close()
        except Exception as e:
            results[i] = {'error': repr(e)}
    threads = [threading.Thread(target=one, args=(i,)) for i in range(args.streams)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    out = meter.result()
    out['errors'] = [r['error'] for r in results if r and 'error' in r]
    if args.dir == 'up':
        # what the server received: the client's count includes socket buffers
        got = sum(r.get('bytes', 0) for r in results if r)
        secs = max((r.get('seconds', 0) for r in results if r), default=0)
        out['received_bytes'] = got
        out['mbps'] = round(got * 8 / secs / 1e6, 2) if secs else 0
        out['per_second_mbps'] = [round(sum(x), 2) for x in zip(*[r.get('per_second_mbps', []) for r in results if r])]
    print(json.dumps(out), flush=True)


def verify(args):
    seed = random.randrange(1 << 30)
    if args.dir == 'up':
        c = connect(args, {'op': 'verify-up', 'seed': seed}, 600)
        gen = stream(seed)
        left = args.bytes
        while left:
            d = next(gen)[:left]
            c.sendall(d)
            left -= len(d)
        c.shutdown(socket.SHUT_WR)
        r = recv_line(c)
    else:
        c = connect(args, {'op': 'verify-down', 'seed': seed, 'bytes': args.bytes}, 600)
        ck = Checker(seed)
        while True:
            d = c.recv(CHUNK)
            if not d:
                break
            ck.feed(d)
        r = ck.result()
    r['ok'] = r['bytes'] == args.bytes and r['bad_bytes'] == 0
    print(json.dumps(r), flush=True)


def udp(args):
    u = sock(args.server, socket.SOCK_DGRAM, args.bind, args.dev)
    u.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20)
    if not args.bind:
        u.bind(('::' if ':' in args.server else '0.0.0.0', 0))
    req = {'op': 'udp-' + args.dir, 'mbps': args.mbps, 'size': args.size,
           'seconds': args.seconds, 'client_port': u.getsockname()[1]}
    c = connect(args, req, args.seconds + 60)
    port = recv_line(c)['port']
    if args.dir == 'up':
        sent = udp_send(u, (args.server, port), args.mbps, args.size, args.seconds)
        send_line(c, {'sent': sent})
        r = recv_line(c)
    else:
        done, t, until = wait_done(c, args.seconds)
        seqs, delays = udp_receive(u, until)
        t.join(5)
        r = udp_stats(seqs, delays, done.get('sent', 0))
    r.update({'dir': args.dir, 'mbps_offered': args.mbps, 'size': args.size,
              'mbps_received': round(r['received'] * args.size * 8 / args.seconds / 1e6, 2)})
    print(json.dumps(r), flush=True)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest='cmd', required=True)
    s = sub.add_parser('server')
    s.add_argument('--bind', required=True)
    s.add_argument('--port', type=int, default=0)
    s.add_argument('--lifetime', type=float, default=3600)
    for name in ('tcp', 'verify', 'udp'):
        c = sub.add_parser(name)
        c.add_argument('--server', required=True)
        c.add_argument('--port', type=int, required=True)
        c.add_argument('--dir', choices=('up', 'down'), required=True)
        c.add_argument('--bind')
        c.add_argument('--dev')
        if name == 'tcp':
            c.add_argument('--seconds', type=float, default=15)
            c.add_argument('--streams', type=int, default=1)
        if name == 'verify':
            c.add_argument('--bytes', type=int, default=64 << 20)
        if name == 'udp':
            c.add_argument('--mbps', type=float, required=True)
            c.add_argument('--size', type=int, default=1200)
            c.add_argument('--seconds', type=float, default=10)
    args = p.parse_args()
    {'server': server, 'tcp': tcp, 'verify': verify, 'udp': udp}[args.cmd](args)


if __name__ == '__main__':
    main()
