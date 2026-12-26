//! `feColorMatrix`, which every CSS colour filter is a case of (added by Vein).

use vello_common::pixmap::Pixmap;

pub(super) fn apply(m: &[f32; 20], pixmap: &mut Pixmap) {
    for p in pixmap.data_mut() {
        if p.a == 0 && m[19] <= 0.0 {
            continue;
        }
        let a = p.a as f32 / 255.0;
        let un = if p.a == 0 { 0.0 } else { 1.0 / p.a as f32 };
        let c = [p.r as f32 * un, p.g as f32 * un, p.b as f32 * un, a];
        let row = |i: usize| {
            (m[i] * c[0] + m[i + 1] * c[1] + m[i + 2] * c[2] + m[i + 3] * c[3] + m[i + 4])
                .clamp(0.0, 1.0)
        };
        let a = row(15) * 255.0;
        p.r = (row(0) * a + 0.5) as u8;
        p.g = (row(5) * a + 0.5) as u8;
        p.b = (row(10) * a + 0.5) as u8;
        p.a = (a + 0.5) as u8;
    }
}
