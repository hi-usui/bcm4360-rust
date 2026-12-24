//! Loader for the op streams written by `tools/trace_ops.py`.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(clippy::upper_case_acronyms)]
pub enum OpKind {
    R8,
    R16,
    R32,
    W8,
    W16,
    W32,
    AR32,
    AW32,
}

#[derive(Clone, Debug)]
pub struct Op {
    pub seq: usize,
    pub kind: OpKind,
    pub core: u16,
    pub off: u16,
    pub val: u32,
    pub func: String,
}

/// One externally called b43-next function and its register ops.
#[derive(Clone, Debug)]
pub struct Segment {
    pub name: String,
    pub start: usize,
    pub end: usize,
}

pub struct Trace {
    pub ops: Vec<Op>,
    pub segments: Vec<Segment>,
}

pub fn load(path: &str) -> Trace {
    let text = std::fs::read_to_string(path).expect("op stream");
    let mut ops = Vec::new();
    let mut segments: Vec<Segment> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("== ") {
            if let Some(last) = segments.last_mut() {
                last.end = ops.len();
            }
            segments.push(Segment { name: rest.to_string(), start: ops.len(), end: ops.len() });
            continue;
        }
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 8 || p[2] == "h" {
            continue;
        }
        let kind = match p[3] {
            "R8" => OpKind::R8,
            "R16" => OpKind::R16,
            "R32" => OpKind::R32,
            "W8" => OpKind::W8,
            "W16" => OpKind::W16,
            "W32" => OpKind::W32,
            "AR32" => OpKind::AR32,
            "AW32" => OpKind::AW32,
            _ => continue,
        };
        ops.push(Op {
            seq: p[0].parse().unwrap(),
            kind,
            core: u16::from_str_radix(p[4], 16).unwrap(),
            off: u16::from_str_radix(p[5], 16).unwrap(),
            val: u32::from_str_radix(p[6], 16).unwrap(),
            func: p[7].to_string(),
        });
    }
    if let Some(last) = segments.last_mut() {
        last.end = ops.len();
    }
    Trace { ops, segments }
}
