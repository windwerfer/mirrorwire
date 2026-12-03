//! Picture size and frame interval handed to ScreenCaptureKit. Pure logic.
//!
//! The scaling happens inside ScreenCaptureKit (on the GPU), so the CPU copy out of the callback
//! is already at encode size: a 5K iMac (5120x2880) would otherwise cost 59 MB per frame.

use mirrorwire_media::encode::EncoderConfig;

/// Largest picture the presenter asks ScreenCaptureKit for by default. The encoders accept up to
/// 4096x2304, but a BGRA copy of that is 38 MB per frame on the CPU; 2560x1440 (15 MB) is the
/// start value until the iMac numbers say otherwise (plan 3.2, "measure, don't guess").
pub const DEFAULT_CAP: (u32, u32) = (2560, 1440);

/// Highest frame rate asked of ScreenCaptureKit ("max" in the GUI asks for 240).
pub const MAX_CAPTURE_FPS: u32 = 120;

/// The output size for a display of `native` pixels: the same aspect, even, never larger than
/// `cap` (default [`DEFAULT_CAP`]), never an upscale. Same rule as the encoder's own size
/// resolution, so the encoder then opens at exactly this size.
pub fn capture_size(native: (u32, u32), cap: Option<(u32, u32)>) -> (u32, u32) {
    let config = EncoderConfig {
        max_size: Some(cap.unwrap_or(DEFAULT_CAP)),
        ..EncoderConfig::default()
    };
    config.resolved_size(native.0, native.1)
}

/// `SCStreamConfiguration.minimumFrameInterval` as a `CMTime` value and timescale: 1/fps.
pub fn frame_interval(fps: u32) -> (i64, i32) {
    (1, fps.clamp(1, MAX_CAPTURE_FPS) as i32)
}

/// The pixel size of a display from its size in points and its scale factor (a Retina display
/// has 2). Rounds, never returns 0.
pub fn pixels_from_points(points: (f64, f64), scale: f64) -> (u32, u32) {
    let scale = if scale.is_finite() && scale >= 1.0 {
        scale
    } else {
        1.0
    };
    let px = |p: f64| {
        if p.is_finite() && p >= 1.0 {
            (p * scale).round().min(f64::from(u32::MAX)) as u32
        } else {
            1
        }
    };
    (px(points.0), px(points.1))
}

/// Why a copied frame was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyError {
    /// Rows are narrower than the picture needs, or the sizes overflow.
    BadGeometry,
    /// The mapped memory is shorter than `stride * rows`.
    Short { have: usize, need: usize },
}

/// Copy `rows` rows of a locked pixel buffer into an owned buffer, keeping the source stride.
/// The slice comes from the unsafe code in `sys.rs`; this part is safe and checked, so the
/// length rules are tested without a Mac.
pub fn copy_rows(
    src: &[u8],
    stride: usize,
    row_bytes: usize,
    rows: usize,
) -> Result<Vec<u8>, CopyError> {
    if stride < row_bytes || row_bytes == 0 || rows == 0 {
        return Err(CopyError::BadGeometry);
    }
    let need = stride.checked_mul(rows).ok_or(CopyError::BadGeometry)?;
    match src.get(..need) {
        Some(all) => Ok(all.to_vec()),
        None => Err(CopyError::Short {
            have: src.len(),
            need,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_5k_imac_is_scaled_to_the_default_cap_keeping_the_aspect() {
        assert_eq!(capture_size((5120, 2880), None), (2560, 1440));
        assert_eq!(capture_size((2880, 1800), None), (2304, 1440));
        assert_eq!(capture_size((3840, 2160), None), (2560, 1440));
    }

    #[test]
    fn a_small_display_is_never_upscaled_and_sizes_are_even() {
        assert_eq!(capture_size((1920, 1080), None), (1920, 1080));
        assert_eq!(capture_size((1280, 800), None), (1280, 800));
        assert_eq!(capture_size((1919, 1081), None), (1918, 1080));
        assert_eq!(capture_size((0, 0), None), (2, 2));
    }

    #[test]
    fn an_explicit_cap_wins() {
        assert_eq!(capture_size((5120, 2880), Some((1280, 720))), (1280, 720));
        assert_eq!(capture_size((1920, 1080), Some((4096, 2304))), (1920, 1080));
    }

    #[test]
    fn the_frame_interval_follows_the_fps_within_bounds() {
        assert_eq!(frame_interval(60), (1, 60));
        assert_eq!(frame_interval(30), (1, 30));
        assert_eq!(frame_interval(240), (1, MAX_CAPTURE_FPS as i32));
        assert_eq!(frame_interval(0), (1, 1));
    }

    #[test]
    fn points_become_pixels_with_the_scale_factor() {
        assert_eq!(pixels_from_points((2560.0, 1440.0), 2.0), (5120, 2880));
        assert_eq!(pixels_from_points((1440.0, 900.0), 1.0), (1440, 900));
        assert_eq!(pixels_from_points((1440.5, 900.0), 2.0), (2881, 1800));
        // Hostile or broken values never give 0 or a panic.
        assert_eq!(pixels_from_points((f64::NAN, -5.0), f64::NAN), (1, 1));
        assert_eq!(pixels_from_points((0.0, f64::INFINITY), 0.0), (1, 1));
    }

    #[test]
    fn the_copy_keeps_the_stride_and_reads_only_what_the_rows_need() {
        // 3 pixels of 4 bytes per row, stride 16 (4 bytes of padding), 2 rows, plus slack.
        let src: Vec<u8> = (0..40).collect();
        let copy = copy_rows(&src, 16, 12, 2).unwrap_or_default();
        assert_eq!(copy.len(), 32);
        assert_eq!(copy.get(16), Some(&16));
    }

    #[test]
    fn a_short_or_inconsistent_buffer_is_rejected_not_read() {
        let src = vec![0u8; 31];
        assert_eq!(
            copy_rows(&src, 16, 12, 2),
            Err(CopyError::Short { have: 31, need: 32 })
        );
        assert_eq!(copy_rows(&src, 8, 12, 2), Err(CopyError::BadGeometry));
        assert_eq!(copy_rows(&src, 16, 12, 0), Err(CopyError::BadGeometry));
        assert_eq!(copy_rows(&src, 16, 0, 2), Err(CopyError::BadGeometry));
        assert_eq!(
            copy_rows(&src, usize::MAX, 4, 3),
            Err(CopyError::BadGeometry)
        );
    }
}
