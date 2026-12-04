//! The backend-neutral half of "GPU texture to encoder" (plan 3.3, section 3.4): the arithmetic
//! that decides how a mapped texture is copied into a tightly packed BGRA frame, and the content
//! size tracking that tells a backend when to resize its frame pool. Pure, so the only
//! unchecked-looking step (a slice over mapped GPU memory in `sys/readback.rs`) is guarded by
//! numbers that are tested here.

/// What to copy out of a mapped texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyPlan {
    /// Pixels per row and rows actually copied (the content size, clipped to the texture).
    pub width: u32,
    pub height: u32,
    /// Bytes per row of the output (`width * 4`, no padding).
    pub out_stride: usize,
    /// Bytes the mapped slice must cover so every row can be read.
    pub mapped_len: usize,
}

pub const BYTES_PER_PIXEL: usize = 4;

/// Plan the copy of a `content` area out of a texture of `texture` size mapped with
/// `row_pitch` bytes per row. Errors (as text for the log) on zero sizes or arithmetic overflow;
/// never panics. The content is clipped to the texture, since a frame pool larger or smaller
/// than the content leaves the rest undefined.
pub fn plan_copy(
    content: (u32, u32),
    texture: (u32, u32),
    row_pitch: usize,
) -> Result<CopyPlan, String> {
    let width = content.0.min(texture.0);
    let height = content.1.min(texture.1);
    if width == 0 || height == 0 {
        return Err(format!("empty capture size {}x{}", content.0, content.1));
    }
    let row_bytes = (width as usize)
        .checked_mul(BYTES_PER_PIXEL)
        .ok_or("row size overflows")?;
    if row_pitch < row_bytes {
        return Err(format!(
            "row pitch {row_pitch} is smaller than a row of {row_bytes} bytes"
        ));
    }
    // The last row needs only `row_bytes`, not a full pitch.
    let mapped_len = (height as usize - 1)
        .checked_mul(row_pitch)
        .and_then(|v| v.checked_add(row_bytes))
        .ok_or("mapped size overflows")?;
    Ok(CopyPlan {
        width,
        height,
        out_stride: row_bytes,
        mapped_len,
    })
}

/// Copy rows from `src` (rows `row_pitch` apart) into `out` (resized to fit), as planned.
/// `src` must be at least `plan.mapped_len` long; returns `false` (nothing written) if not.
pub fn copy_rows(plan: &CopyPlan, src: &[u8], row_pitch: usize, out: &mut Vec<u8>) -> bool {
    if src.len() < plan.mapped_len {
        return false;
    }
    let total = plan.out_stride * plan.height as usize;
    out.clear();
    out.reserve(total);
    for row in 0..plan.height as usize {
        let start = row * row_pitch;
        match src.get(start..start + plan.out_stride) {
            Some(r) => out.extend_from_slice(r),
            None => return false,
        }
    }
    true
}

/// What a backend does about the size a frame reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeAction {
    /// Same size as the pool: nothing to do.
    Keep,
    /// The content changed size (resolution or scaling change): recreate the frame pool at
    /// this size. The frame in hand is still copied (clipped to what the texture has).
    Recreate(u32, u32),
    /// Windows reported a zero size (monitor off): skip the frame.
    Skip,
}

/// Remembers the size of the frame pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeTracker {
    pool: (u32, u32),
}

impl SizeTracker {
    pub fn new(pool: (u32, u32)) -> Self {
        Self { pool }
    }

    pub fn observe(&mut self, content: (u32, u32)) -> SizeAction {
        if content.0 == 0 || content.1 == 0 {
            SizeAction::Skip
        } else if content == self.pool {
            SizeAction::Keep
        } else {
            self.pool = content;
            SizeAction::Recreate(content.0, content.1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_padded_pitch_is_unpadded_into_tight_rows() {
        // 3x2 pixels, pitch 16 (4 bytes of padding per row).
        let plan = plan_copy((3, 2), (3, 2), 16).unwrap();
        assert_eq!(plan.out_stride, 12);
        assert_eq!(plan.mapped_len, 16 + 12);
        let src: Vec<u8> = (0..28).collect();
        let mut out = Vec::new();
        assert!(copy_rows(&plan, &src, 16, &mut out));
        let want: Vec<u8> = (0..12).chain(16..28).collect();
        assert_eq!(out, want);
    }

    #[test]
    fn content_is_clipped_to_the_texture() {
        let plan = plan_copy((2000, 1200), (1920, 1080), 1920 * 4).unwrap();
        assert_eq!((plan.width, plan.height), (1920, 1080));
        let small = plan_copy((100, 50), (1920, 1080), 1920 * 4).unwrap();
        assert_eq!(
            (small.width, small.height, small.out_stride),
            (100, 50, 400)
        );
    }

    #[test]
    fn bad_numbers_are_errors_not_panics() {
        assert!(plan_copy((0, 10), (10, 10), 40).is_err());
        assert!(plan_copy((10, 10), (10, 10), 39).is_err());
        // Huge sizes with a huge pitch overflow the length and are refused.
        assert!(plan_copy((u32::MAX, u32::MAX), (u32::MAX, u32::MAX), usize::MAX).is_err());
        let plan = plan_copy((4, 4), (4, 4), 16).unwrap();
        let mut out = Vec::new();
        assert!(!copy_rows(&plan, &[0u8; 10], 16, &mut out), "short source");
    }

    #[test]
    fn a_size_change_recreates_once_and_zero_is_skipped() {
        let mut t = SizeTracker::new((1920, 1080));
        assert_eq!(t.observe((1920, 1080)), SizeAction::Keep);
        assert_eq!(t.observe((2560, 1440)), SizeAction::Recreate(2560, 1440));
        assert_eq!(t.observe((2560, 1440)), SizeAction::Keep);
        assert_eq!(t.observe((0, 0)), SizeAction::Skip);
        assert_eq!(t.observe((2560, 1440)), SizeAction::Keep);
    }
}
