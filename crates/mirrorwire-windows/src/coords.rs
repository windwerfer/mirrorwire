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

/// The virtual desktop: the bounding rectangle of all monitors (Microsoft's definition of the
/// "virtual screen", `GetSystemMetrics` `SM_*VIRTUALSCREEN`). Computed from our own monitor
/// list instead of `GetSystemMetrics`, which is documented as not DPI aware: both then come
/// from the same `EnumDisplayMonitors` pass and agree. `None` for an empty list.
pub fn virtual_desktop(monitors: &[crate::monitor::MonitorInfo]) -> Option<Rect> {
    monitors.iter().map(|m| m.rect).reduce(Rect::union)
}

/// A virtual-desktop pixel to the 0..=65535 range of `MOUSEEVENTF_ABSOLUTE |
/// MOUSEEVENTF_VIRTUALDESK` ("coordinates map to the entire virtual desktop", MOUSEINPUT docs).
///
/// The first pixel is 0 and the last pixel is 65535, so the edges of the shared monitor stay on
/// the monitor. Microsoft does not document how Windows turns `n` back into a pixel; the tests
/// check the result against both common readings (`floor(n * extent / 65536)` and
/// `round(n * (extent - 1) / 65535)`) for every pixel of several desktop sizes. Hardware step 6
/// confirms the corners. A pixel outside the desktop is clamped onto it.
pub fn normalise_virtual(point: (i32, i32), desktop: Rect) -> (i32, i32) {
    (
        normalise_axis(point.0, desktop.x, desktop.width),
        normalise_axis(point.1, desktop.y, desktop.height),
    )
}

fn normalise_axis(p: i32, origin: i32, extent: u32) -> i32 {
    if extent <= 1 {
        return 0;
    }
    let max = i64::from(extent) - 1;
    let offset = (i64::from(p) - i64::from(origin)).clamp(0, max);
    // The two readings of Windows' inverse mapping both land on the pixel when `n` is the
    // larger of the two candidates (proved for every pixel by the tests): the rounded
    // `offset * 65535 / max`, and the smallest `n` with `floor(n * extent / 65536) = offset`.
    let rounded = (offset * i64::from(WIRE_MAX) * 2 + max) / (max * 2);
    let extent = max + 1;
    let floor_min = (offset * 65536 + extent - 1) / extent;
    let n = rounded.max(floor_min);
    i32::try_from(n)
        .unwrap_or(WIRE_MAX as i32)
        .min(WIRE_MAX as i32)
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

    fn desk(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn primary_only_desktop_edges_are_0_and_65535() {
        let d = desk(0, 0, 1920, 1080);
        assert_eq!(normalise_virtual((0, 0), d), (0, 0));
        assert_eq!(normalise_virtual((1919, 1079), d), (65535, 65535));
    }

    #[test]
    fn monitor_left_of_and_above_primary_has_a_negative_origin() {
        // Left monitor 1280x1024 at -1280,-200 beside a 1920x1080 primary at 0,0.
        let d = desk(-1280, -200, 3200, 1280);
        assert_eq!(normalise_virtual((-1280, -200), d), (0, 0));
        assert_eq!(normalise_virtual((1919, 1079), d), (65535, 65535));
        let (nx, ny) = normalise_virtual((0, 0), d);
        assert!((26000..=26500).contains(&nx), "{nx}");
        assert!((10000..=11000).contains(&ny), "{ny}");
    }

    #[test]
    fn the_shared_monitor_edges_stay_inside_that_monitor() {
        // The captured monitor is the right one of two (negative origin for the left one).
        let left = desk(-1920, 0, 1920, 1080);
        let right = desk(0, 0, 2560, 1440);
        let d = left.union(right);
        assert_eq!(d, desk(-1920, 0, 4480, 1440));
        for (mx, my) in [(0u16, 0u16), (65535, 65535), (0, 65535), (65535, 0)] {
            let p = wire_to_virtual_desktop(right, mx, my);
            let n = normalise_virtual(p, d);
            assert_eq!(windows_floor(n, d), p, "floor reading");
            assert_eq!(windows_round(n, d), p, "round reading");
            assert!(right.x <= p.0 && i64::from(p.0) < right.right());
            assert!(right.y <= p.1 && i64::from(p.1) < right.bottom());
        }
    }

    /// Reading 1 of how Windows maps `n` back to a pixel.
    fn windows_floor(n: (i32, i32), d: Rect) -> (i32, i32) {
        let f = |n: i32, o: i32, e: u32| o + (i64::from(n) * i64::from(e) / 65536) as i32;
        (f(n.0, d.x, d.width), f(n.1, d.y, d.height))
    }

    /// Reading 2.
    fn windows_round(n: (i32, i32), d: Rect) -> (i32, i32) {
        let f = |n: i32, o: i32, e: u32| {
            o + ((i64::from(n) * (i64::from(e) - 1) + 32767) / 65535) as i32
        };
        (f(n.0, d.x, d.width), f(n.1, d.y, d.height))
    }

    #[test]
    fn every_pixel_round_trips_under_both_readings() {
        // 125% and 150% scaling change the physical size of a desktop (for example 1920x1080
        // at 100% is 1536x864 logical at 125% and 1280x720 at 150%); with a per-monitor aware
        // process every value here is already physical, so only the physical sizes matter.
        for (w, h) in [
            (1920u32, 1080u32),
            (2560, 1440),
            (3840, 2160),
            (1366, 768),
            (4480, 1440),
        ] {
            let d = desk(-1000, -300, w, h);
            for px in 0..w as i32 {
                let n = normalise_virtual((d.x + px, d.y), d);
                assert_eq!(windows_round(n, d).0, d.x + px, "round w={w} px={px}");
                assert_eq!(windows_floor(n, d).0, d.x + px, "floor w={w} px={px}");
            }
            for py in 0..h as i32 {
                let n = normalise_virtual((d.x, d.y + py), d);
                assert_eq!(windows_round(n, d).1, d.y + py, "round h={h} py={py}");
                assert_eq!(windows_floor(n, d).1, d.y + py, "floor h={h} py={py}");
            }
        }
    }

    #[test]
    fn out_of_range_and_degenerate_desktops_never_panic() {
        let d = desk(0, 0, 100, 100);
        assert_eq!(normalise_virtual((-5, 500), d), (0, 65535));
        assert_eq!(normalise_virtual((i32::MIN, i32::MAX), d), (0, 65535));
        assert_eq!(normalise_virtual((3, 3), desk(0, 0, 1, 0)), (0, 0));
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
