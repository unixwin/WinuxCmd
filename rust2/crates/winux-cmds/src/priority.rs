//! Windows process priority classes shared by nice, renice and ps.
//! Keep this conversion independent of the Windows child launcher.
//! The reverse thresholds intentionally differ between nice and renice.

pub(crate) const NORMAL_PRIORITY_CLASS: u32 = 0x20;
pub(crate) const IDLE_PRIORITY_CLASS: u32 = 0x40;
pub(crate) const HIGH_PRIORITY_CLASS: u32 = 0x80;
pub(crate) const REALTIME_PRIORITY_CLASS: u32 = 0x100;
pub(crate) const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
pub(crate) const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x8000;

pub(crate) fn niceness_from_priority_class(class: u32) -> i32 {
    match class {
        HIGH_PRIORITY_CLASS => -10,
        ABOVE_NORMAL_PRIORITY_CLASS => -5,
        BELOW_NORMAL_PRIORITY_CLASS => 10,
        IDLE_PRIORITY_CLASS => 19,
        REALTIME_PRIORITY_CLASS => -20,
        _ => 0,
    }
}

#[test]
fn windows_class_to_nice_value() {
    for (class, expected) in [
        (IDLE_PRIORITY_CLASS, 19),
        (BELOW_NORMAL_PRIORITY_CLASS, 10),
        (NORMAL_PRIORITY_CLASS, 0),
        (ABOVE_NORMAL_PRIORITY_CLASS, -5),
        (HIGH_PRIORITY_CLASS, -10),
        (REALTIME_PRIORITY_CLASS, -20),
        (0, 0),
    ] {
        assert_eq!(niceness_from_priority_class(class), expected);
    }
}
