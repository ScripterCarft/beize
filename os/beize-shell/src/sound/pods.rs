//! PipeWire's native protocol, as much of it as the shell speaks (`routes`):
//! messages, and the PODs in them (`spa/pod/`), read and written.

use std::io;

/// spa/utils/type.h: the POD types read and written.
pub const NONE: u32 = 1;
pub const BOOL: u32 = 2;
pub const ID: u32 = 3;
pub const INT: u32 = 4;
pub const FLOAT: u32 = 6;
pub const STRING: u32 = 8;
pub const ARRAY: u32 = 13;
pub const STRUCT: u32 = 14;
pub const OBJECT: u32 = 15;

/// A message's header: object id, opcode and size, sequence, descriptors.
pub const HEADER: usize = 16;

/// A message as read: the object it is for, its opcode, its body, and its
/// size with the header.
pub type Message<'a> = (u32, u8, &'a [u8], usize);

/// The 32-bit word at `at` in `bytes`, if they reach so far.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(*bytes.get(at..)?.first_chunk::<4>()?))
}

/// The next whole message in `bytes`: its object, opcode, body and size
/// with its header. None until all of it came.
pub fn next_message(bytes: &[u8]) -> io::Result<Option<Message<'_>>> {
    let (Some(id), Some(sized), Some(fds)) = (word(bytes, 0), word(bytes, 4), word(bytes, 12))
    else {
        return Ok(None);
    };
    let (opcode, size) = ((sized >> 24) as u8, (sized & 0xff_ffff) as usize);
    if fds != 0 {
        // Descriptors (shared memory) are for clients that play: none
        // asked for here.
        return Err(io::Error::other("PipeWire sent descriptors"));
    }
    if bytes.len() < HEADER + size {
        return Ok(None);
    }
    Ok(Some((
        id,
        opcode,
        &bytes[HEADER..HEADER + size],
        HEADER + size,
    )))
}

/// Appends a message to the object `id`.
pub fn message(out: &mut Vec<u8>, id: u32, opcode: u8, body: &[u8]) {
    out.extend(id.to_ne_bytes());
    out.extend(((u32::from(opcode) << 24) | body.len() as u32).to_ne_bytes());
    out.extend(0u32.to_ne_bytes());
    out.extend(0u32.to_ne_bytes());
    out.extend(body);
}

/// A POD: its type and body.
#[derive(Clone, Copy, Debug)]
pub struct Pod<'a> {
    pub kind: u32,
    pub body: &'a [u8],
}

impl<'a> Pod<'a> {
    /// The POD at the start of `bytes`, and the bytes after it (padded to 8).
    pub fn read(bytes: &'a [u8]) -> Option<(Pod<'a>, &'a [u8])> {
        let size = u32::from_ne_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
        let kind = u32::from_ne_bytes(bytes.get(4..8)?.try_into().ok()?);
        let body = bytes.get(8..8 + size)?;
        let rest = bytes.get((8 + size).next_multiple_of(8)..).unwrap_or(&[]);
        Some((Pod { kind, body }, rest))
    }

    fn word(&self, kind: u32) -> Option<u32> {
        (self.kind == kind)
            .then(|| Some(u32::from_ne_bytes(self.body.get(0..4)?.try_into().ok()?)))
            .flatten()
    }

    pub fn int(&self) -> Option<i32> {
        self.word(INT).map(|w| w as i32)
    }

    pub fn id(&self) -> Option<u32> {
        self.word(ID)
    }

    pub fn bool(&self) -> Option<bool> {
        self.word(BOOL).map(|w| w != 0)
    }

    pub fn string(&self) -> Option<String> {
        if self.kind != STRING {
            return None;
        }
        let text = self.body.split(|&b| b == 0).next()?;
        Some(String::from_utf8_lossy(text).into_owned())
    }

    /// An array of floats.
    pub fn floats(&self) -> Option<Vec<f32>> {
        if self.kind != ARRAY {
            return None;
        }
        let size = u32::from_ne_bytes(self.body.get(0..4)?.try_into().ok()?) as usize;
        let kind = u32::from_ne_bytes(self.body.get(4..8)?.try_into().ok()?);
        if kind != FLOAT || size != 4 {
            return None;
        }
        Some(
            self.body[8..]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_ne_bytes(*c))
                .collect(),
        )
    }

    /// An object's properties: key and value.
    pub fn properties(&self) -> Option<Vec<(u32, Pod<'a>)>> {
        if self.kind != OBJECT {
            return None;
        }
        let mut rest = self.body.get(8..)?;
        let mut properties = Vec::new();
        while rest.len() >= 8 {
            let key = u32::from_ne_bytes(rest[0..4].try_into().ok()?);
            let (value, after) = Pod::read(&rest[8..])?;
            properties.push((key, value));
            rest = after;
        }
        Some(properties)
    }
}

/// The fields of a struct, read in order; none once one does not fit.
pub struct Fields<'a> {
    pub rest: &'a [u8],
}

impl<'a> Fields<'a> {
    pub fn of_struct(bytes: &'a [u8]) -> Fields<'a> {
        let rest = match Pod::read(bytes) {
            Some((pod, _)) if pod.kind == STRUCT => pod.body,
            _ => &[],
        };
        Fields { rest }
    }

    pub fn pod(&mut self) -> Option<Pod<'a>> {
        let (pod, rest) = Pod::read(self.rest)?;
        self.rest = rest;
        Some(pod)
    }

    pub fn int(&mut self) -> Option<i32> {
        self.pod()?.int()
    }

    pub fn id(&mut self) -> Option<u32> {
        self.pod()?.id()
    }

    pub fn string(&mut self) -> Option<String> {
        self.pod()?.string()
    }

    /// An object's properties: a struct with their count, then each key and
    /// value.
    pub fn dictionary(&mut self) -> Vec<(String, String)> {
        let Some(pod) = self.pod().filter(|p| p.kind == STRUCT) else {
            return Vec::new();
        };
        let mut fields = Fields { rest: pod.body };
        let _count = fields.int();
        std::iter::from_fn(|| Some((fields.string()?, fields.string()?))).collect()
    }
}

/// Writes a POD of `kind` with `body`, padded to 8.
pub fn pod(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    out.extend((body.len() as u32).to_ne_bytes());
    out.extend(kind.to_ne_bytes());
    out.extend(body);
    out.resize(out.len().next_multiple_of(8), 0);
}

pub fn pod_struct(fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut body = Vec::new();
    fill(&mut body);
    let mut out = Vec::new();
    pod(&mut out, STRUCT, &body);
    out
}

pub fn int(out: &mut Vec<u8>, value: i32) {
    pod(out, INT, &value.to_ne_bytes());
}

pub fn string(out: &mut Vec<u8>, value: &str) {
    let mut body = value.as_bytes().to_vec();
    body.push(0);
    pod(out, STRING, &body);
}
