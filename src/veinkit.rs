//! The way into the part of Vein that is written in Blood (`blood/`): the loops that touch every pixel.

unsafe extern "C" {
    fn vk_screen_row(from: *const u8, from_len: usize, to: *mut u32, to_len: usize);
    fn vk_premultiply_row(from: *const u8, from_len: usize, to: *mut u8, to_len: usize);
    #[allow(clippy::too_many_arguments)]
    fn vk_video_row(y: *const u8, y_len: usize, u: *const u8, u_len: usize, v: *const u8, v_len: usize, sub: u32, rv: i32, gu: i32, gv: i32, bu: i32, to: *mut u8, to_len: usize);
}

/// Red, green, blue and alpha bytes into the 0x00RRGGBB that a window takes
pub fn screen_row(from: &[u8], to: &mut [u32]) {
    unsafe { vk_screen_row(from.as_ptr(), from.len(), to.as_mut_ptr(), to.len()) }
}
/// Multiplies the colours by their alpha
pub fn premultiply_row(from: &[u8], to: &mut [u8]) {
    unsafe { vk_premultiply_row(from.as_ptr(), from.len(), to.as_mut_ptr(), to.len()) }
}
/// A row of a video picture into colours. With `half`, two pixels share a sample of `u` and `v`.
pub fn video_row(y: &[u8], u: &[u8], v: &[u8], half: bool, [rv, gu, gv, bu]: [i32; 4], to: &mut [u8]) {
    unsafe { vk_video_row(y.as_ptr(), y.len(), u.as_ptr(), u.len(), v.as_ptr(), v.len(), half as u32, rv, gu, gv, bu, to.as_mut_ptr(), to.len()) }
}

#[cfg(test)]
mod tests {
    /// The same sums as in Blood, one pixel at a time
    #[test]
    fn same_as_rust() {
        let mut r = 1u64;
        let px: Vec<u8> = (0..40_000).map(|_| { r ^= r << 13; r ^= r >> 7; r ^= r << 17; (r >> 24) as u8 }).collect();
        for w in (0..70).chain([1919, 1920]) {
            let mut a = vec![0u32; w];
            super::screen_row(&px[..w * 4], &mut a);
            assert!(a.iter().zip(px.as_chunks::<4>().0).all(|(d, s)| *d == u32::from_be_bytes([0, s[0], s[1], s[2]])));
            for sub in [0, 1] {
                for k in [[1836, 218, 546, 2163], [1634, 401, 832, 2066]] {
                    let (n, mut out) = ((w + sub) >> sub, vec![0u8; w * 4]);
                    let (y, u, v) = (&px[..w], &px[5000..][..n], &px[9000..][..n]);
                    super::video_row(y, u, v, sub == 1, k, &mut out);
                    for (i, o) in out.as_chunks::<4>().0.iter().enumerate() {
                        let (y, u, v) = ((y[i] as i32 - 16) * 1192 + 512, u[i >> sub] as i32 - 128, v[i >> sub] as i32 - 128);
                        let c = |x: i32| (x >> 10).clamp(0, 255) as u8;
                        assert_eq!(*o, [c(y + k[0] * v), c(y - k[1] * u - k[2] * v), c(y + k[3] * u), 255]);
                    }
                }
            }
        }
        // Every colour with every alpha
        let all: Vec<u8> = (0..=65535u32).flat_map(|n| [n as u8, 255 - n as u8, n as u8 / 2, (n >> 8) as u8]).collect();
        let mut out = vec![0; all.len()];
        super::premultiply_row(&all, &mut out);
        for (o, f) in out.as_chunks::<4>().0.iter().zip(all.as_chunks::<4>().0) {
            let m = |v: u8| ((v as u32 * f[3] as u32 + 127) / 255) as u8;
            assert_eq!(*o, [m(f[0]), m(f[1]), m(f[2]), f[3]]);
        }
    }
}
