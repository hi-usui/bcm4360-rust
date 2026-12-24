#!/usr/bin/env python3
"""Translate plain-data C structs (and enums) of b43-next into Rust.

usage: gen_structs.py <header-or-c> [struct-name ...] [--enum name ...]
Only scalar, array, nested-struct and enum members are supported; every
generated struct is plain data (all-zero bytes are a valid value).
"""
import re, sys

SCALAR = {
    'u8': 'u8', 'u16': 'u16', 'u32': 'u32', 'u64': 'u64',
    's8': 'i8', 's16': 'i16', 's32': 'i32', 's64': 'i64',
    'char': 'u8', 'int': 'i32', 'unsigned int': 'u32', 'unsigned': 'u32',
    'unsigned long': 'u64', 'long': 'i64', 'bool': 'bool', 'size_t': 'usize',
    'unsigned char': 'u8', 'signed char': 'i8', 'short': 'i16', 'unsigned short': 'u16',
}

def camel(name):
    for p in ('b43_', 'ssbn_', 'bcmn_'):
        if name.startswith(p):
            name = name[len(p):]
    return ''.join(w[:1].upper() + w[1:] for w in name.split('_') if w)

def strip_comments(s):
    s = re.sub(r'/\*.*?\*/', ' ', s, flags=re.S)
    return re.sub(r'//[^\n]*', ' ', s)

def find_block(text, kind, name):
    m = re.search(r'\b%s\s+%s\s*\{' % (kind, re.escape(name)), text)
    if not m:
        raise SystemExit(f'{kind} {name} not found')
    i = m.end() - 1; d = 0
    while True:
        if text[i] == '{': d += 1
        elif text[i] == '}':
            d -= 1
            if d == 0: break
        i += 1
    return text[m.end():i]

def split_members(body):
    out, d, cur = [], 0, ''
    for ch in body:
        cur += ch
        if ch == '{': d += 1
        elif ch == '}': d -= 1
        elif ch == ';' and d == 0:
            out.append(cur.strip()[:-1].strip()); cur = ''
    return [m for m in out if m]

def dims(decl, consts):
    ds = re.findall(r'\[([^\]]+)\]', decl)
    name = re.sub(r'\[.*', '', decl).strip()
    return name, [d.strip() for d in ds]

def rtype(base, ds):
    t = base
    for d in reversed(ds):
        t = f'[{t}; {d} as usize]' if not d.isdigit() else f'[{t}; {d}]'
    return t

def gen_struct(text, cname, rname, extra, consts):
    body = split_members(find_block(text, 'struct', cname))
    fields = []
    for mem in body:
        mem = re.sub(r'__aligned\([^)]*\)|__packed|__attribute__\(\([^)]*\)\)', '', mem).strip()
        if mem.startswith(('struct', 'union')) and '{' in mem:
            inner = mem[mem.index('{') + 1:mem.rindex('}')]
            after = mem[mem.rindex('}') + 1:].strip()
            iname = rname + camel(after.split('[')[0] or 'anon')
            extra.append(gen_anon(inner, iname, extra, consts))
            n, ds = dims(after, consts)
            fields.append((n, rtype(iname, ds)))
            continue
        m = re.match(r'^(const\s+)?(struct\s+\w+|enum\s+\w+|unsigned\s+int|unsigned\s+long|unsigned\s+char|unsigned\s+short|signed\s+char|unsigned|\w+)\s+(.*)$', mem)
        if not m:
            fields.append((None, f'/* unsupported: {mem} */')); continue
        base, rest = m.group(2), m.group(3)
        if '*' in rest or '(' in rest:
            fields.append((None, f'/* pointer skipped: {mem} */')); continue
        if base.startswith('struct '):
            bt = camel(base.split()[1])
        elif base.startswith('enum '):
            bt = camel(base.split()[1])
        else:
            bt = SCALAR.get(base)
            if bt is None:
                fields.append((None, f'/* unsupported type: {mem} */')); continue
        for decl in rest.split(','):
            n, ds = dims(decl.strip(), consts)
            fields.append((n, rtype(bt, ds)))
    return emit(rname, fields)

def gen_anon(inner, iname, extra, consts):
    fake = f'struct __anon {{{inner}}};'
    return gen_struct(fake, '__anon', iname, extra, consts)

def emit(rname, fields):
    lines = ['#[repr(C)]', '#[derive(Clone, Copy)]', f'pub struct {rname} {{']
    for n, t in fields:
        if n is None:
            lines.append(f'    {t}')
        else:
            if n in ('type', 'ref', 'mod', 'fn', 'match', 'loop', 'move', 'impl', 'use'):
                n = 'r#' + n
            lines.append(f'    pub {n}: {t},')
    lines.append('}')
    lines.append(f'impl {rname} {{ pub const fn zeroed() -> Self {{ unsafe {{ core::mem::zeroed() }} }} }}')
    lines.append(f'impl Default for {rname} {{ fn default() -> Self {{ Self::zeroed() }} }}')
    return '\n'.join(lines)

def gen_enum(text, cname):
    body = find_block(text, 'enum', cname)
    rname = camel(cname)
    out = [f'pub type {rname} = u32;']
    val = -1
    for item in body.split(','):
        item = item.strip()
        if not item: continue
        if '=' in item:
            n, v = [x.strip() for x in item.split('=', 1)]
            try:
                val = int(eval(re.sub(r'\b(0x[0-9a-fA-F]+|\d+)[uUlL]*', r'\1', v), {}, KNOWN))
            except Exception:
                out.append(f'// unsupported enum value {item}'); continue
        else:
            n = item; val += 1
        KNOWN[n] = val
        out.append(f'pub const {n}: {rname} = {val};')
    return '\n'.join(out)

KNOWN = {}
def main():
    path = sys.argv[1]
    text = strip_comments(open(path, errors='replace').read())
    text = re.sub(r'#ifdef CONFIG_B43_NEXT_DEBUG.*?#endif', '', text, flags=re.S)
    text = re.sub(r'^#.*$', '', text, flags=re.M)
    structs, enums, mode = [], [], 'struct'
    for a in sys.argv[2:]:
        if a == '--enum': mode = 'enum'; continue
        if a == '--struct': mode = 'struct'; continue
        (enums if mode == 'enum' else structs).append(a)
    extra, out = [], []
    for e in enums:
        out.append(gen_enum(text, e))
    for s in structs:
        cname, _, rname = s.partition('=')
        out.append(gen_struct(text, cname, rname or camel(cname), extra, {}))
    print('\n\n'.join(extra + out))

main()
