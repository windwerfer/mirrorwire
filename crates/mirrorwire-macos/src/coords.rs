//! Protocol coordinates to macOS display points (M2, plan section 5.3). Pure; the display
//! bounds come from `CGDisplayBounds` in `input.rs`.
//!
//! `CGEvent` positions are *global display coordinates in points*: the origin is the top-left
//! corner of the main display, y grows downwards, and other displays sit at arbitrary (also
//! negative) origins. The Retina backing scale never enters: a 2x display of 2560x1440 pixels
//! is 1280x720 points, and that is what `CGDisplayBounds` reports and what an event takes.

/// The captured display's frame in global points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Largest edge accepted (points); anything bigger is a broken answer, not a display.
const MAX_EDGE: f64 = 65536.0;

impl DisplayBounds {
    /// `None` for a rectangle that is not a usable display (zero or negative size, not finite,
    /// absurd): a display that is gone reports an empty or null rectangle.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Option<Self> {
        let finite = [x, y, width, height].iter().all(|v| v.is_finite());
        let sane = width > 0.0 && height > 0.0 && width <= MAX_EDGE && height <= MAX_EDGE;
        (finite && sane && x.abs() <= MAX_EDGE && y.abs() <= MAX_EDGE).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }
}

/// Where `(x, y)` (0..=65535 over the whole picture) lands in global points. 0 is the
/// display's top-left point and 65535 its last point (`size - 1`), so an edge value stays
/// inside this display and never reaches the neighbour that starts at `origin + size`.
pub fn map_to_display(x: u16, y: u16, bounds: &DisplayBounds) -> (f64, f64) {
    let axis = |v: u16, origin: f64, size: f64| {
        let last = (size - 1.0).max(0.0);
        origin + f64::from(v) / 65535.0 * last
    };
    (
        axis(x, bounds.x, bounds.width),
        axis(y, bounds.y, bounds.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x: f64, y: f64, w: f64, h: f64) -> DisplayBounds {
        DisplayBounds::new(x, y, w, h).expect("valid bounds")
    }

    #[test]
    fn main_display_1x_maps_corners_and_centre() {
        let d = b(0.0, 0.0, 1920.0, 1080.0);
        assert_eq!(map_to_display(0, 0, &d), (0.0, 0.0));
        assert_eq!(map_to_display(65535, 65535, &d), (1919.0, 1079.0));
        let (cx, cy) = map_to_display(32768, 32768, &d);
        assert!(
            (cx - 959.5).abs() < 0.1 && (cy - 539.5).abs() < 0.1,
            "{cx} {cy}"
        );
    }

    #[test]
    fn retina_2x_uses_points_not_pixels() {
        // 5120x2880 pixels at scale 2 is 2560x1440 points: the event must land in 0..2559.
        let d = b(0.0, 0.0, 2560.0, 1440.0);
        assert_eq!(map_to_display(65535, 65535, &d), (2559.0, 1439.0));
        let (qx, qy) = map_to_display(16384, 49152, &d);
        assert!(
            (qx - 640.0).abs() < 0.5 && (qy - 1079.5).abs() < 0.5,
            "{qx} {qy}"
        );
    }

    #[test]
    fn display_left_of_and_above_main_has_negative_origin() {
        let left = b(-1920.0, 0.0, 1920.0, 1080.0);
        assert_eq!(map_to_display(0, 0, &left), (-1920.0, 0.0));
        assert_eq!(map_to_display(65535, 65535, &left), (-1.0, 1079.0));
        let above = b(100.0, -1080.0, 1920.0, 1080.0);
        assert_eq!(map_to_display(0, 0, &above), (100.0, -1080.0));
        assert_eq!(map_to_display(65535, 65535, &above), (2019.0, -1.0));
    }

    #[test]
    fn edge_value_never_reaches_the_next_display() {
        // A main display with a second one to its right: 65535 stays on the main display.
        let main = b(0.0, 0.0, 1440.0, 900.0);
        let (x, y) = map_to_display(65535, 65535, &main);
        assert!(x < main.x + main.width && y < main.y + main.height);
        assert!(x >= main.x && y >= main.y);
    }

    #[test]
    fn every_value_stays_inside_the_bounds() {
        let d = b(-1280.0, 200.5, 1280.0, 720.0);
        for v in [0u16, 1, 255, 32767, 32768, 65534, 65535] {
            let (x, y) = map_to_display(v, v, &d);
            assert!(x >= d.x && x <= d.x + d.width - 1.0, "{x}");
            assert!(y >= d.y && y <= d.y + d.height - 1.0, "{y}");
        }
    }

    #[test]
    fn tiny_display_does_not_go_negative() {
        let d = b(10.0, 10.0, 0.5, 0.5);
        assert_eq!(map_to_display(65535, 65535, &d), (10.0, 10.0));
    }

    #[test]
    fn bounds_that_are_not_a_display_are_refused() {
        assert_eq!(DisplayBounds::new(0.0, 0.0, 0.0, 100.0), None);
        assert_eq!(DisplayBounds::new(0.0, 0.0, 100.0, -1.0), None);
        assert_eq!(DisplayBounds::new(f64::NAN, 0.0, 100.0, 100.0), None);
        assert_eq!(DisplayBounds::new(0.0, 0.0, f64::INFINITY, 100.0), None);
        assert_eq!(DisplayBounds::new(0.0, 0.0, 1e9, 100.0), None);
        assert_eq!(DisplayBounds::new(1e9, 0.0, 100.0, 100.0), None);
    }
}
