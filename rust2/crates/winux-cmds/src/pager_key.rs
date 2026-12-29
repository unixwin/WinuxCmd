// SPDX-License-Identifier: MIT
//! Key-phase protocol shared by less and more. Document reads are unframed.
use winux_core::{ConsoleSize, Io};

pub(crate) enum Event {
    Byte(u8),
    Nav(u8),
    Resize(ConsoleSize),
}

pub(crate) fn read_event(io: &mut Io) -> Option<Event> {
    let mut byte = [0];
    io.stdin.read_exact(&mut byte).ok()?;
    if byte[0] != 0 {
        return Some(Event::Byte(byte[0]));
    }
    io.stdin.read_exact(&mut byte).ok()?;
    if byte[0] != b'S' {
        return Some(Event::Nav(byte[0]));
    }
    let mut size = [0; 4];
    io.stdin.read_exact(&mut size).ok()?;
    let width = u16::from_le_bytes([size[0], size[1]]);
    let height = u16::from_le_bytes([size[2], size[3]]);
    Some(Event::Resize(ConsoleSize::new(
        usize::from(width.max(1)),
        usize::from(height.max(2)),
    )))
}
