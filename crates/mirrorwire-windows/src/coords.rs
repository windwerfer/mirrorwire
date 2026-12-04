//! Coordinate and DPI arithmetic shared by every backend and by input (W2): the wire carries
//! 0..=65535 over the shared picture; the OS wants pixels on the virtual desktop. Pure.

use crate::monitor::Rect;

/// The wire's full scale (`RemoteInput::Pointer` x/y, protocol.md).
pub const WIRE_MAX: u32 = 65535;

/// A wire coordinate along one axis to a pixel offset inside `0..extent` (rounded to nearest,
/// clamped to the last pixel, so the far edge of the picture is the last pixel of the monitor).
pub fn wire_to_pixel(wire: u16, extent: u32) -> u32 {
    if extent == 0 {
        return 0;
    }
    let scaled =
        (u64::from(wire) * u64::from(extent - 1) + u64::from(WIRE_MAX) / 2) / u64::from(WIRE_MAX);
    u32::try_from(scaled).unwrap_or(extent - 1).min(extent - 1)
}

/// A wire point over the shared monitor to a point on the virtual desktop.
pub fn wire_to_virtual_desktop(monitor: Rect, x: u16, y: u16) -> (i32, i32) {
    let px = i64::from(monitor.x) + i64::from(wire_to_pixel(x, monitor.width));
    let py = i64::from(monitor.y) + i64::from(wire_to_pixel(y, monitor.height));
    (
        i32::try_from(px).unwrap_or(i32::MAX),
        i32::try_from(py).unwrap_or(i32::MAX),
    )
}

/// Display scaling in percent from a monitor DPI (96 dpi = 100%). Rounded; `0` dpi is unknown.
pub fn scale_percent(dpi: u32) -> Option<u32> {
    (dpi > 0).then(|| (u64::from(dpi) * 100 + 48) as u32 / 96)
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Rect = Rect {
        x: 1920,
        y: -200,
        width: 2560,
        height: 1440,
    };

    #[test]
    fn corners_of_the_picture_are_corners_of_the_monitor() {
        assert_eq!(wire_to_virtual_desktop(M, 0, 0), (1920, -200));
        assert_eq!(
            wire_to_virtual_desktop(M, 65535, 65535),
            (1920 + 2559, -200 + 1439)
        );
    }

    #[test]
    fn the_middle_is_the_middle_and_a_monitor_left_of_main_keeps_negative_coordinates() {
        let left = Rect {
            x: -1280,
            y: 0,
            width: 1280,
            height: 1024,
        };
        assert_eq!(wire_to_virtual_desktop(left, 0, 0), (-1280, 0));
        let (x, y) = wire_to_virtual_desktop(left, 32768, 32768);
        assert!(
            (-641..=-639).contains(&x) && (511..=512).contains(&y),
            "{x},{y}"
        );
        assert_eq!(wire_to_virtual_desktop(left, 65535, 0), (-1, 0));
    }

    #[test]
    fn a_one_pixel_or_empty_monitor_never_panics() {
        assert_eq!(wire_to_pixel(65535, 1), 0);
        assert_eq!(wire_to_pixel(12345, 0), 0);
        assert_eq!(wire_to_pixel(65535, u32::MAX), u32::MAX - 1);
    }

    #[test]
    fn every_wire_value_stays_inside_the_monitor() {
        for w in [0u16, 1, 100, 32767, 32768, 65534, 65535] {
            assert!(wire_to_pixel(w, 1440) < 1440);
        }
    }

    #[test]
    fn dpi_to_scale() {
        assert_eq!(scale_percent(96), Some(100));
        assert_eq!(scale_percent(120), Some(125));
        assert_eq!(scale_percent(144), Some(150));
        assert_eq!(scale_percent(192), Some(200));
        assert_eq!(scale_percent(0), None);
    }
}
