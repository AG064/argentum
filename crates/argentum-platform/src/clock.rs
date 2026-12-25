// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The clock on the wall.

/// Seconds the local time is ahead of UTC now. Other systems than Windows show UTC
/// until their call is added.
#[cfg(windows)]
pub fn local_offset_seconds() -> i32 {
    use windows_sys::Win32::System::Time::{
        GetTimeZoneInformation, TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
    };
    const STANDARD: u32 = 1;
    const DAYLIGHT: u32 = 2;
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: the structure is ours, whole, and lives through the call.
    let now = unsafe { GetTimeZoneInformation(&mut zone) };
    // Minutes to add to the local time to get UTC.
    let behind = match now {
        TIME_ZONE_ID_INVALID => return 0,
        STANDARD => zone.Bias + zone.StandardBias,
        DAYLIGHT => zone.Bias + zone.DaylightBias,
        _ => zone.Bias,
    };
    -behind * 60
}

#[cfg(not(windows))]
pub const fn local_offset_seconds() -> i32 {
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn no_place_is_further_from_utc_than_a_day() {
        let offset = super::local_offset_seconds();
        assert!((-12 * 3600..=14 * 3600).contains(&offset), "{offset}");
        assert_eq!(offset % 900, 0, "{offset}");
    }
}
