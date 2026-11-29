//! YUV 4:2:0 → RGBA on the CPU, for `AImage` planes with any row and pixel
//! stride (I420 has pixel stride 1, NV12/NV21 views have 2). BT.601,
//! limited range (protocol.md §3), the same matrix as the desktop GL shader.

/// One plane of an image: bytes, row stride, pixel stride.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub data: &'a [u8],
    pub row_stride: usize,
    pub pixel_stride: usize,
}

impl Plane<'_> {
    #[inline]
    fn at(&self, x: usize, y: usize) -> u8 {
        self.data
            .get(y * self.row_stride + x * self.pixel_stride)
            .copied()
            .unwrap_or(128)
    }
}

/// Converts into `out` (resized to `w * h * 4`). Out-of-range plane reads
/// (short last rows on some drivers) give grey instead of a panic.
pub fn to_rgba(w: usize, h: usize, y: Plane, u: Plane, v: Plane, out: &mut Vec<u8>) {
    out.resize(w * h * 4, 255);
    if w == 0 || h == 0 {
        return;
    }
    for (row, line) in out.chunks_exact_mut(w * 4).enumerate().take(h) {
        let crow = row / 2;
        for (col, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let luma = 1192 * (y.at(col, row) as i32 - 16) + 512;
            let cb = u.at(col / 2, crow) as i32 - 128;
            let cr = v.at(col / 2, crow) as i32 - 128;
            // Fixed point (x1024, rounded) of l = 1.1644 (y - 16), r = l + 1.5960 cr,
            // g = l - 0.3918 cb - 0.8130 cr, b = l + 2.0172 cb.
            let r = (luma + 1634 * cr) >> 10;
            let g = (luma - 401 * cb - 832 * cr) >> 10;
            let b = (luma + 2066 * cb) >> 10;
            *px = [
                r.clamp(0, 255) as u8,
                g.clamp(0, 255) as u8,
                b.clamp(0, 255) as u8,
                255,
            ];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(data: &[u8], row_stride: usize) -> Plane<'_> {
        Plane {
            data,
            row_stride,
            pixel_stride: 1,
        }
    }

    #[test]
    fn black_white_and_grey_use_the_limited_range() {
        let c = [128u8; 4];
        let mut out = Vec::new();
        for (luma, want) in [(16u8, 0u8), (235, 255), (126, 128), (0, 0), (255, 255)] {
            let y = [luma; 16];
            to_rgba(4, 4, p(&y, 4), p(&c, 2), p(&c, 2), &mut out);
            assert!(
                out.chunks(4).all(|px| px == [want, want, want, 255]),
                "Y {luma}: {:?}",
                &out[..4]
            );
        }
        // Truncated chroma (driver quirk): grey, no panic.
        let y = [126u8; 16];
        to_rgba(4, 4, p(&y, 4), p(&c[..1], 2), p(&c[..1], 2), &mut out);
        assert!(out.chunks(4).all(|px| px == [128, 128, 128, 255]));
    }

    #[test]
    fn primaries_are_bt601() {
        for (yuv, want) in [
            ([81u8, 90, 240], [255u8, 0, 0]),
            ([145, 54, 34], [0, 255, 0]),
            ([41, 240, 110], [0, 0, 255]),
        ] {
            let mut out = Vec::new();
            let [y, u, v] = yuv;
            to_rgba(2, 2, p(&[y; 4], 2), p(&[u], 1), p(&[v], 1), &mut out);
            for (got, want) in out.iter().zip(want) {
                assert!(got.abs_diff(want) <= 3, "{yuv:?}: {:?}", &out[..4]);
            }
        }
    }

    #[test]
    fn interleaved_chroma_uses_pixel_stride() {
        // NV12 view: U at even, V at odd bytes, pixel stride 2.
        let uv = [90u8, 240];
        let u = Plane {
            data: &uv,
            row_stride: 2,
            pixel_stride: 2,
        };
        let v = Plane {
            data: &uv[1..],
            row_stride: 2,
            pixel_stride: 2,
        };
        let mut out = Vec::new();
        to_rgba(2, 2, p(&[81; 4], 2), u, v, &mut out);
        assert!(
            out[0] > 240 && out[1] < 20 && out[2] < 20,
            "{:?}",
            &out[..4]
        );
    }
}
