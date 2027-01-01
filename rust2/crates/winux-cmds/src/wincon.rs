//! One declaration of the Win32 console API for the whole crate.
//!
//! `stty` and `ls` each used to declare their own copies of these imports,
//! and the two dictions disagreed (`isize` handles vs `*mut c_void`, a chatty
//! `ConsoleScreenBufferInfo` with named sub-structs vs a `[i16; N]` one), so
//! rustc emitted `clashing_extern_declarations` for every shared symbol on
//! every build (`GetStdHandle`, `CreateFileW`, `CloseHandle`,
//! `GetConsoleMode`, `GetConsoleScreenBufferInfo`). Two spellings of one
//! import are also two chances to get the ABI wrong, which is the reason this
//! module exists rather than a lint allow.
//!
//! The declarations are structural twins of the ones the file-system modules
//! (`fs_win`, `cp::winfs`, `du`, `find::winfs`, `tail::sys`) already carry:
//! same parameter order, same `*mut c_void` security/template placeholder,
//! same return types. Those modules keep their own copies because each one
//! documents the flags it passes; this module is the console entry point that
//! `stty` and `ls` share.
//!
//! Layouts are pinned by the test at the bottom: `COORD` is two `SHORT`s,
//! `SMALL_RECT` four, and `CONSOLE_SCREEN_BUFFER_INFO` (22 bytes) is
//! `COORD` + `COORD` + `WORD` + `SMALL_RECT` + `COORD` with 2-byte alignment.

use std::ffi::c_void;

pub type Handle = *mut c_void;

pub const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

/// `GetStdHandle` selector for the process's stdin (winbase.h STD_INPUT_HANDLE).
pub const STD_INPUT_HANDLE: u32 = -10i32 as u32;
/// `GetStdHandle` selector for the process's stdout (STD_OUTPUT_HANDLE).
pub const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SmallRect {
    pub left: i16,
    pub top: i16,
    pub right: i16,
    pub bottom: i16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct ConsoleScreenBufferInfo {
    pub dw_size: Coord,
    pub dw_cursor_position: Coord,
    pub w_attributes: u16,
    pub sr_window: SmallRect,
    pub dw_maximum_window_size: Coord,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    pub fn GetStdHandle(which: u32) -> Handle;
    pub fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    pub fn CloseHandle(h: Handle) -> i32;
    pub fn GetConsoleMode(h: Handle, mode: *mut u32) -> i32;
    pub fn SetConsoleMode(h: Handle, mode: u32) -> i32;
    pub fn GetConsoleScreenBufferInfo(h: Handle, info: *mut ConsoleScreenBufferInfo) -> i32;
    pub fn SetConsoleWindowInfo(h: Handle, absolute: i32, rect: *const SmallRect) -> i32;
    pub fn SetConsoleScreenBufferSize(h: Handle, size: Coord) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three structs cross the ABI boundary, so their layout is part of
    /// the contract: a field typed `i32` or an extra pad would silently move
    /// `sr_window` and read the wrong window size.
    #[test]
    fn console_structs_keep_their_win32_layout() {
        use std::mem::size_of;
        assert_eq!(size_of::<Coord>(), 4);
        assert_eq!(size_of::<SmallRect>(), 8);
        assert_eq!(size_of::<ConsoleScreenBufferInfo>(), 22);
        // COORD/COORD/WORD then SMALL_RECT at offset 10 — the value `ls`
        // reads as `window` and `stty` reads as `sr_window`.
        assert_eq!(std::mem::offset_of!(ConsoleScreenBufferInfo, sr_window), 10);
        assert_eq!(
            std::mem::offset_of!(ConsoleScreenBufferInfo, dw_maximum_window_size),
            18
        );
    }
}
