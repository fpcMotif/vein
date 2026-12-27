//! Safe Rust bindings to Vein's unified pure-Blood native engine (`blood/` -> `libveinkit.a`).
//!
//! Covers all `vk_*` C11 exports across:
//! - SIMD pixel & video row kernels (`screen_row`, `premultiply_*`, `unpremultiply_*`, `rgba_to_rgb`, `video_row`)
//! - Image & SVG inspection, straight-to-premultiplied RGBA8 decode, and PNG/JPEG/WebP/GIF/BMP/QOI/PPM encoding
//! - Zero-trust ISO-BMFF MP4 & fragmented MP4 (`fMP4`) demuxing (`mp4` submodule matching `src/mp4.rs`)
//! - Cryptography (`hash`, `hmac`, `aes_gcm`, `chacha20_poly1305`, `derive` PBKDF2/HKDF, Ed25519, X25519, `ct_eq`)
//! - Compression & checksums (`compress`, `decompress` for Gzip/Zlib/DeflateRaw/Brotli/Zstd, `crc32`, `adler32`)
//! - Base64, Hex, UTS-46 IDNA (`idna_to_ascii`/`idna_to_unicode`), and DOM child LIS reconciliation (`dom_lis`, `dom_reconcile`)
//! - ECMAScript lexer/module live-binding compiler (`js_script`, `js_module`) & Node.js v22 resolver (`node_resolve`)
//! - Pure-Blood SQLite 3 (`SqliteDb`, `SqliteStmt` over `pkg/bsqlite`)
#![allow(dead_code)]

use std::ffi::{CStr, c_char};
use std::fmt;

/// `@repr(C)` per-track fragment decode state (`40` bytes, `8`-byte aligned) matching `veinkit_Mp4TrackState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mp4TrackState {
    pub id: u32,
    pub default_dur: u32,
    pub default_size: u32,
    pub default_flags: u32,
    pub scale: f64,
    pub shift: f64,
    pub next_ticks: u64,
}

const _: () = {
    assert!(std::mem::size_of::<Mp4TrackState>() == 40);
    assert!(std::mem::align_of::<Mp4TrackState>() == 8);
};

#[allow(clippy::too_many_arguments)]
unsafe extern "C" {
    // Blood embedding runtime hooks
    fn blood_thread_enter() -> i32;
    fn blood_thread_leave();
    fn blood_last_trap_code() -> i32;
    fn blood_last_trap_msg() -> *const c_char;

    // 1. Pixels & Video Row Kernels
    fn vk_screen_row(from: *const u8, from_len: usize, to: *mut u32, to_len: usize);
    fn vk_premultiply_row(from: *const u8, from_len: usize, to: *mut u8, to_len: usize);
    fn vk_premultiply_in_place(px: *mut u8, px_len: usize);
    fn vk_unpremultiply_row(from: *const u8, from_len: usize, to: *mut u8, to_len: usize);
    fn vk_unpremultiply_in_place(px: *mut u8, px_len: usize);
    fn vk_rgba_to_rgb(from: *const u8, from_len: usize, to: *mut u8, to_len: usize);
    fn vk_video_row(
        y: *const u8,
        y_len: usize,
        u: *const u8,
        u_len: usize,
        v: *const u8,
        v_len: usize,
        sub: u32,
        rv: i32,
        gu: i32,
        gv: i32,
        bu: i32,
        to: *mut u8,
        to_len: usize,
    );

    // 2. Images & SVG
    fn vk_image_inspect(
        bytes: *const u8,
        bytes_len: usize,
        max_side: u32,
        out_header: *mut u8,
        out_header_len: usize,
    ) -> i32;
    fn vk_image_decode_premul_into(
        bytes: *const u8,
        bytes_len: usize,
        max_side: u32,
        out_pixels: *mut u8,
        out_pixels_len: usize,
        out_meta: *mut u32,
        out_meta_len: usize,
    ) -> i32;
    fn vk_image_encode_png(
        premul_rgba: *const u8,
        premul_rgba_len: usize,
        w: u32,
        h: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_image_encode_jpeg(
        premul_rgba: *const u8,
        premul_rgba_len: usize,
        w: u32,
        h: u32,
        quality: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_image_encode_webp(
        premul_rgba: *const u8,
        premul_rgba_len: usize,
        w: u32,
        h: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_image_encode_gif(
        premul_rgba: *const u8,
        premul_rgba_len: usize,
        w: u32,
        h: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_image_encode_bmp(
        premul_rgba: *const u8,
        premul_rgba_len: usize,
        w: u32,
        h: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_image_encode_qoi(
        premul_rgba: *const u8,
        premul_rgba_len: usize,
        w: u32,
        h: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_image_encode_ppm(
        premul_rgba: *const u8,
        premul_rgba_len: usize,
        w: u32,
        h: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;

    // 3. MP4 / fMP4 Demuxer
    fn vk_mp4_head(
        data: *const u8,
        data_len: usize,
        out_kind: *mut u8,
        out_kind_len: usize,
        out_sizes: *mut u64,
        out_sizes_len: usize,
    ) -> i32;
    fn vk_mp4_sidx(
        sidx_body: *const u8,
        sidx_body_len: usize,
        out_duration: *mut f64,
        out_duration_len: usize,
    ) -> i32;
    fn vk_mp4_avc(
        avcc: *const u8,
        avcc_len: usize,
        out: *mut u8,
        out_len: usize,
        out_nal_len: *mut u32,
        out_nal_len_len: usize,
    ) -> i64;
    fn vk_mp4_parse_moov(
        moov_body: *const u8,
        moov_body_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_mp4_parse_moof(
        moof_body: *const u8,
        moof_body_len: usize,
        from: u64,
        tracks: *mut Mp4TrackState,
        tracks_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;

    // 4. Cryptography
    fn vk_hash(
        kind: u32,
        data: *const u8,
        data_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i32;
    fn vk_hmac(
        kind: u32,
        key: *const u8,
        key_len: usize,
        data: *const u8,
        data_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i32;
    fn vk_aes_gcm(
        seal: u32,
        key: *const u8,
        key_len: usize,
        nonce: *const u8,
        nonce_len: usize,
        aad: *const u8,
        aad_len: usize,
        data: *const u8,
        data_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_chacha20_poly1305(
        seal: u32,
        key: *const u8,
        key_len: usize,
        nonce: *const u8,
        nonce_len: usize,
        aad: *const u8,
        aad_len: usize,
        data: *const u8,
        data_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_derive(
        kind: u32,
        key: *const u8,
        key_len: usize,
        salt: *const u8,
        salt_len: usize,
        info: *const u8,
        info_len: usize,
        turns: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i32;
    fn vk_ed25519_public(
        seed: *const u8,
        seed_len: usize,
        pub_out: *mut u8,
        pub_out_len: usize,
    ) -> i32;
    fn vk_ed25519_sign(
        seed: *const u8,
        seed_len: usize,
        msg: *const u8,
        msg_len: usize,
        sig_out: *mut u8,
        sig_out_len: usize,
    ) -> i32;
    fn vk_ed25519_verify(
        pub_key: *const u8,
        pub_key_len: usize,
        msg: *const u8,
        msg_len: usize,
        sig: *const u8,
        sig_len: usize,
    ) -> i32;
    fn vk_x25519_public(
        priv_key: *const u8,
        priv_key_len: usize,
        pub_out: *mut u8,
        pub_out_len: usize,
    ) -> i32;
    fn vk_x25519_shared(
        priv_key: *const u8,
        priv_key_len: usize,
        peer_pub: *const u8,
        peer_pub_len: usize,
        shared_out: *mut u8,
        shared_out_len: usize,
    ) -> i32;
    fn vk_ct_eq(a: *const u8, a_len: usize, b: *const u8, b_len: usize) -> i32;

    // 5. Compression, Checksums & Result Buffers
    fn vk_compress(
        format: u32,
        level: i32,
        input: *const u8,
        input_len: usize,
        out_handle: *mut u64,
        out_len: *mut u64,
    ) -> i32;
    fn vk_decompress(
        format: u32,
        max_out: u64,
        input: *const u8,
        input_len: usize,
        out_handle: *mut u64,
        out_len: *mut u64,
    ) -> i32;
    fn vk_compress_into(
        format: u32,
        level: i32,
        input: *const u8,
        input_len: usize,
        out: *mut u8,
        out_len: usize,
        out_handle: *mut u64,
        out_actual_len: *mut u64,
    ) -> i32;
    fn vk_decompress_into(
        format: u32,
        max_out: u64,
        input: *const u8,
        input_len: usize,
        out: *mut u8,
        out_len: usize,
        out_handle: *mut u64,
        out_actual_len: *mut u64,
    ) -> i32;
    fn vk_buf_len(handle: u64) -> u64;
    fn vk_buf_read(handle: u64, offset: u64, dst: *mut u8, dst_len: usize) -> i64;
    fn vk_buf_take(handle: u64, dst: *mut u8, dst_len: usize) -> i64;
    fn vk_buf_free(handle: u64) -> i32;
    fn vk_crc32(init: u32, data: *const u8, data_len: usize) -> u32;
    fn vk_adler32(init: u32, data: *const u8, data_len: usize) -> u32;

    // 6. Codecs, IDNA & DOM LIS Reconciliation
    fn vk_base64_encoded_len(input_len: u64, pad: u32) -> u64;
    fn vk_base64_encode(
        input: *const u8,
        input_len: usize,
        url_safe: u32,
        pad: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_base64_decode(
        input: *const u8,
        input_len: usize,
        mode: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_hex_encode(
        input: *const u8,
        input_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_hex_decode(
        input: *const u8,
        input_len: usize,
        strict: u32,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_u16le_pack_latin1(
        u16_le: *const u8,
        u16_le_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_base64_decode_u16le(
        u16_le: *const u8,
        u16_le_len: usize,
        mode: u32,
        scratch: *mut u8,
        scratch_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_utf16le_utf8_len(u16_le: *const u8, u16_le_len: usize) -> u64;
    fn vk_utf16le_to_utf8(
        u16_le: *const u8,
        u16_le_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_idna_to_ascii(
        domain: *const u8,
        domain_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_idna_to_unicode(
        domain: *const u8,
        domain_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn vk_dom_lis(
        old_ids: *const u32,
        old_ids_len: usize,
        new_ids: *const u32,
        new_ids_len: usize,
        stay_flags: *mut u8,
        stay_flags_len: usize,
    ) -> u64;
    fn vk_dom_reconcile(
        old_ids: *const u32,
        old_ids_len: usize,
        new_ids: *const u32,
        new_ids_len: usize,
        stay_new: *mut u8,
        stay_new_len: usize,
        keep_old: *mut u8,
        keep_old_len: usize,
    ) -> u64;

    // 7. JS Module Compiler & Node Resolver
    fn vk_js_script(
        code: *const u8,
        code_len: usize,
        out: *mut u8,
        out_len: usize,
        out_len_slot: *mut u64,
        out_len_slot_len: usize,
    ) -> i32;
    fn vk_js_module(
        code: *const u8,
        code_len: usize,
        out_body: *mut u8,
        out_body_len: usize,
        out_deps: *mut u8,
        out_deps_len: usize,
        out_lens: *mut u64,
        out_lens_len: usize,
    ) -> i32;
    fn vk_node_resolve(
        specifier: *const u8,
        specifier_len: usize,
        importer: *const u8,
        importer_len: usize,
        is_esm: u32,
        out_path: *mut u8,
        out_path_len: usize,
        out_meta: *mut u64,
        out_meta_len: usize,
    ) -> i32;

    // 8. SQLite 3 (`pkg/bsqlite`)
    fn vk_sqlite_open(
        path: *const u8,
        path_len: usize,
        flags: u32,
        db_out: *mut u64,
        err_out: *mut u8,
        err_out_len: usize,
        err_len: *mut u64,
    ) -> i32;
    fn vk_sqlite_close(db: u64) -> i32;
    fn vk_sqlite_exec(db: u64, sql: *const u8, sql_len: usize) -> i32;
    fn vk_sqlite_prepare(db: u64, sql: *const u8, sql_len: usize, stmt_out: *mut u64) -> i32;
    fn vk_sqlite_step(stmt: u64) -> i32;
    fn vk_sqlite_reset(stmt: u64) -> i32;
    fn vk_sqlite_finalize(stmt: u64) -> i32;
    fn vk_sqlite_clear_bindings(stmt: u64) -> i32;
    fn vk_sqlite_param_count(stmt: u64) -> i32;
    fn vk_sqlite_param_index(stmt: u64, name: *const u8, name_len: usize) -> i32;
    fn vk_sqlite_param_name(
        stmt: u64,
        index: u32,
        out: *mut u8,
        out_len: usize,
        needed: *mut u64,
    ) -> i32;
    fn vk_sqlite_bind_null(stmt: u64, index: u32) -> i32;
    fn vk_sqlite_bind_int(stmt: u64, index: u32, val: i64) -> i32;
    fn vk_sqlite_bind_double(stmt: u64, index: u32, val: f64) -> i32;
    fn vk_sqlite_bind_text(stmt: u64, index: u32, val: *const u8, val_len: usize) -> i32;
    fn vk_sqlite_bind_blob(stmt: u64, index: u32, val: *const u8, val_len: usize) -> i32;
    fn vk_sqlite_column_count(stmt: u64) -> i32;
    fn vk_sqlite_column_type(stmt: u64, col: u32) -> i32;
    fn vk_sqlite_column_name(
        stmt: u64,
        col: u32,
        out: *mut u8,
        out_len: usize,
        needed: *mut u64,
    ) -> i32;
    fn vk_sqlite_column_int(stmt: u64, col: u32) -> i64;
    fn vk_sqlite_column_double(stmt: u64, col: u32) -> f64;
    fn vk_sqlite_column_text(
        stmt: u64,
        col: u32,
        out: *mut u8,
        out_len: usize,
        needed: *mut u64,
    ) -> i32;
    fn vk_sqlite_column_blob(
        stmt: u64,
        col: u32,
        out: *mut u8,
        out_len: usize,
        needed: *mut u64,
    ) -> i32;
    fn vk_sqlite_changes(db: u64) -> i64;
    fn vk_sqlite_total_changes(db: u64) -> i64;
    fn vk_sqlite_last_insert_rowid(db: u64) -> i64;
    fn vk_sqlite_autocommit(db: u64) -> i32;
    fn vk_sqlite_stmt_sql(stmt: u64, out: *mut u8, out_len: usize, needed: *mut u64) -> i32;
    fn vk_sqlite_errmsg(handle: u64, out: *mut u8, out_len: usize, needed: *mut u64) -> i32;
    fn vk_sqlite_set_real_clock(db: u64, enabled: u32) -> i32;
    fn vk_sqlite_set_clock_ns(db: u64, wall_ns: i64, zone_offset_s: i32) -> i32;
}

// ============================================================================
// Foreign Thread Lifecycle & Slice Pointer Helpers
// ============================================================================

struct BloodThreadGuard;

impl Drop for BloodThreadGuard {
    fn drop(&mut self) {
        unsafe { blood_thread_leave() };
    }
}

thread_local! {
    static BLOOD_THREAD: BloodThreadGuard = {
        unsafe { let _ = blood_thread_enter(); }
        BloodThreadGuard
    };
}

/// Registers the calling foreign OS thread with Blood's thread-local arena exit hook once per thread.
/// Safe to call repeatedly and safe during TLS teardown (`try_with`).
#[inline]
pub fn thread_enter() {
    let _ = BLOOD_THREAD.try_with(|_| {});
}

/// Returns `(trap_code, trap_message)` if the most recent Blood FFI call on this thread trapped.
pub fn last_trap() -> Option<(i32, String)> {
    let code = unsafe { blood_last_trap_code() };
    if code == 0 {
        return None;
    }
    let msg_ptr = unsafe { blood_last_trap_msg() };
    let msg = if msg_ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(msg_ptr) }.to_string_lossy().into_owned()
    };
    Some((code, msg))
}

/// Passes `(NULL, 0)` for empty read-only slices per Blood's C11 pointer-aliasing contract,
/// preventing false overlap between two zero-length Rust slices sharing `NonNull::dangling()`.
#[inline(always)]
fn ro_slice<T>(s: &[T]) -> (*const T, usize) {
    if s.is_empty() {
        (std::ptr::null(), 0)
    } else {
        (s.as_ptr(), s.len())
    }
}

/// Passes `(NULL, 0)` for empty mutable slices per Blood's C11 pointer-aliasing contract.
#[inline(always)]
fn rw_slice<T>(s: &mut [T]) -> (*mut T, usize) {
    if s.is_empty() {
        (std::ptr::null_mut(), 0)
    } else {
        (s.as_mut_ptr(), s.len())
    }
}

// ============================================================================
// 1. Pixels & Video Row Kernels
// ============================================================================

/// Red, green, blue and alpha bytes into the 0x00RRGGBB that a window takes
pub fn screen_row(from: &[u8], to: &mut [u32]) {
    let (fp, fl) = ro_slice(from);
    let (tp, tl) = rw_slice(to);
    unsafe { vk_screen_row(fp, fl, tp, tl) }
}

/// Multiplies the colours by their alpha
pub fn premultiply_row(from: &[u8], to: &mut [u8]) {
    let (fp, fl) = ro_slice(from);
    let (tp, tl) = rw_slice(to);
    unsafe { vk_premultiply_row(fp, fl, tp, tl) }
}

/// Premultiplies straight RGBA8 pixels in place using exact `(c * a + 127) / 255` rounding.
pub fn premultiply_in_place(px: &mut [u8]) {
    let (p, l) = rw_slice(px);
    unsafe { vk_premultiply_in_place(p, l) }
}

/// Unpremultiplies premultiplied RGBA8 `from` into straight RGBA8 `to`, bit-exact with `canvas::read`.
pub fn unpremultiply_row(from: &[u8], to: &mut [u8]) {
    let (fp, fl) = ro_slice(from);
    let (tp, tl) = rw_slice(to);
    unsafe { vk_unpremultiply_row(fp, fl, tp, tl) }
}

/// Unpremultiplies premultiplied RGBA8 pixels in place, bit-exact with `canvas::read`.
pub fn unpremultiply_in_place(px: &mut [u8]) {
    let (p, l) = rw_slice(px);
    unsafe { vk_unpremultiply_in_place(p, l) }
}

/// Strips the alpha channel from RGBA8 `from` into tightly packed 3-byte RGB8 `to`.
pub fn rgba_to_rgb(from: &[u8], to: &mut [u8]) {
    let (fp, fl) = ro_slice(from);
    let (tp, tl) = rw_slice(to);
    unsafe { vk_rgba_to_rgb(fp, fl, tp, tl) }
}

/// A row of a video picture into colours. With `half`, two pixels share a sample of `u` and `v`.
pub fn video_row(y: &[u8], u: &[u8], v: &[u8], half: bool, [rv, gu, gv, bu]: [i32; 4], to: &mut [u8]) {
    let (yp, yl) = ro_slice(y);
    let (up, ul) = ro_slice(u);
    let (vp, vl) = ro_slice(v);
    let (tp, tl) = rw_slice(to);
    unsafe { vk_video_row(yp, yl, up, ul, vp, vl, half as u32, rv, gu, gv, bu, tp, tl) }
}

// ============================================================================
// 2. Images & SVG (Probe, Decode to Premultiplied RGBA8, Encode)
// ============================================================================

pub const IMAGE_DEFAULT_MAX_SIDE: u32 = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ImageFormat {
    Png = 1,
    Jpeg = 2,
    Gif = 3,
    Webp = 4,
    Bmp = 5,
    Qoi = 6,
    Ppm = 7,
    Svg = 8,
}

impl ImageFormat {
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Png),
            2 => Some(Self::Jpeg),
            3 => Some(Self::Gif),
            4 => Some(Self::Webp),
            5 => Some(Self::Bmp),
            6 => Some(Self::Qoi),
            7 => Some(Self::Ppm),
            8 => Some(Self::Svg),
            _ => None,
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Bmp => "image/bmp",
            Self::Qoi => "image/qoi",
            Self::Ppm => "image/x-portable-pixmap",
            Self::Svg => "image/svg+xml",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub has_alpha: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
    /// Tightly packed premultiplied RGBA8 (`width * height * 4` bytes).
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    Unsupported,
    Malformed,
    PixelLimit,
    BufferTooSmall,
}

impl ImageError {
    fn from_code(rc: i32) -> Self {
        match rc {
            -1 => Self::Unsupported,
            -3 => Self::PixelLimit,
            -4 => Self::BufferTooSmall,
            _ => Self::Malformed,
        }
    }
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("unsupported image format"),
            Self::Malformed => f.write_str("malformed image data"),
            Self::PixelLimit => f.write_str("image exceeds maximum pixel dimensions"),
            Self::BufferTooSmall => f.write_str("destination pixel buffer is too small"),
        }
    }
}

impl std::error::Error for ImageError {}

/// Probes image format and dimensions (`max_side == 0` uses `16_384`) without decoding pixels.
pub fn image_inspect(bytes: &[u8], max_side: u32) -> Result<ImageInfo, ImageError> {
    thread_enter();
    let mut hdr = [0u8; 16];
    let (bp, bl) = ro_slice(bytes);
    let rc = unsafe { vk_image_inspect(bp, bl, max_side, hdr.as_mut_ptr(), hdr.len()) };
    if rc != 0 {
        return Err(ImageError::from_code(rc));
    }
    let width = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let height = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let format = ImageFormat::from_code(hdr[8]).ok_or(ImageError::Unsupported)?;
    Ok(ImageInfo {
        format,
        width,
        height,
        channels: hdr[9],
        has_alpha: hdr[10] != 0,
    })
}

/// Decodes PNG, JPEG, GIF, WebP, BMP, QOI, PPM, or SVG directly into caller-provided `out` (`width * height * 4` premultiplied RGBA8 bytes).
pub fn image_decode_premul_into(bytes: &[u8], max_side: u32, out: &mut [u8]) -> Result<ImageInfo, ImageError> {
    let info = image_inspect(bytes, max_side)?;
    let need = (info.width as usize)
        .checked_mul(info.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ImageError::PixelLimit)?;
    if out.len() < need {
        return Err(ImageError::BufferTooSmall);
    }
    let mut meta = [0u32; 3];
    let (bp, bl) = ro_slice(bytes);
    let (op, ol) = rw_slice(&mut out[..need]);
    let rc = unsafe { vk_image_decode_premul_into(bp, bl, max_side, op, ol, meta.as_mut_ptr(), meta.len()) };
    if rc != 0 {
        return Err(ImageError::from_code(rc));
    }
    let format = ImageFormat::from_code(meta[2] as u8).unwrap_or(info.format);
    Ok(ImageInfo {
        format,
        width: meta[0],
        height: meta[1],
        channels: info.channels,
        has_alpha: info.has_alpha,
    })
}

/// Decodes PNG, JPEG, GIF, WebP, BMP, QOI, PPM, or SVG into an owned premultiplied RGBA8 `DecodedImage`.
pub fn image_decode_premul(bytes: &[u8], max_side: u32) -> Result<DecodedImage, ImageError> {
    let info = image_inspect(bytes, max_side)?;
    let mut len = (info.width as usize)
        .checked_mul(info.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ImageError::PixelLimit)?;
    let mut pixels = vec![0u8; len];
    let mut meta = [0u32; 3];
    let (bp, bl) = ro_slice(bytes);
    let mut rc = unsafe {
        let (op, ol) = rw_slice(&mut pixels);
        vk_image_decode_premul_into(bp, bl, max_side, op, ol, meta.as_mut_ptr(), meta.len())
    };
    if rc == -4 {
        len = (meta[0] as usize)
            .checked_mul(meta[1] as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(ImageError::PixelLimit)?;
        pixels.resize(len, 0);
        let (op, ol) = rw_slice(&mut pixels);
        rc = unsafe { vk_image_decode_premul_into(bp, bl, max_side, op, ol, meta.as_mut_ptr(), meta.len()) };
    }
    if rc != 0 {
        return Err(ImageError::from_code(rc));
    }
    let actual = (meta[0] as usize)
        .checked_mul(meta[1] as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ImageError::PixelLimit)?;
    if actual > pixels.len() {
        return Err(ImageError::BufferTooSmall);
    }
    pixels.truncate(actual);
    Ok(DecodedImage {
        format: ImageFormat::from_code(meta[2] as u8).unwrap_or(info.format),
        width: meta[0],
        height: meta[1],
        pixels,
    })
}

fn encode_image_with(
    w: u32,
    h: u32,
    call: impl Fn(*mut u8, usize) -> i64,
) -> Option<Vec<u8>> {
    thread_enter();
    let guess = (w as usize)
        .saturating_mul(h as usize)
        .clamp(1024, 4 << 20)
        .saturating_add(512);
    let mut out = vec![0u8; guess];
    let mut rc = call(out.as_mut_ptr(), out.len());
    if rc < 0 {
        let needed = usize::try_from(-rc).ok()?;
        out.resize(needed, 0);
        rc = call(out.as_mut_ptr(), out.len());
    }
    if rc <= 0 {
        return None;
    }
    let n = usize::try_from(rc).ok()?;
    if n > out.len() {
        return None;
    }
    out.truncate(n);
    Some(out)
}

/// Encodes premultiplied RGBA8 into PNG (unpremultiplying alpha identically to `canvas::encode`).
pub fn image_encode_png(premul_rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let (pp, pl) = ro_slice(premul_rgba);
    encode_image_with(width, height, |op, ol| unsafe {
        vk_image_encode_png(pp, pl, width, height, op, ol)
    })
}

/// Encodes premultiplied RGBA8 into baseline JPEG (`quality` clamped to `1..=100`, composited on black).
pub fn image_encode_jpeg(premul_rgba: &[u8], width: u32, height: u32, quality: u32) -> Option<Vec<u8>> {
    let (pp, pl) = ro_slice(premul_rgba);
    encode_image_with(width, height, |op, ol| unsafe {
        vk_image_encode_jpeg(pp, pl, width, height, quality, op, ol)
    })
}

/// Encodes premultiplied RGBA8 into lossless WebP (VP8L).
pub fn image_encode_webp(premul_rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let (pp, pl) = ro_slice(premul_rgba);
    encode_image_with(width, height, |op, ol| unsafe {
        vk_image_encode_webp(pp, pl, width, height, op, ol)
    })
}

/// Encodes premultiplied RGBA8 into GIF89a.
pub fn image_encode_gif(premul_rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let (pp, pl) = ro_slice(premul_rgba);
    encode_image_with(width, height, |op, ol| unsafe {
        vk_image_encode_gif(pp, pl, width, height, op, ol)
    })
}

/// Encodes premultiplied RGBA8 into 32-bit V4 BGRA BMP.
pub fn image_encode_bmp(premul_rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let (pp, pl) = ro_slice(premul_rgba);
    encode_image_with(width, height, |op, ol| unsafe {
        vk_image_encode_bmp(pp, pl, width, height, op, ol)
    })
}

/// Encodes premultiplied RGBA8 into QOI.
pub fn image_encode_qoi(premul_rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let (pp, pl) = ro_slice(premul_rgba);
    encode_image_with(width, height, |op, ol| unsafe {
        vk_image_encode_qoi(pp, pl, width, height, op, ol)
    })
}

/// Encodes premultiplied RGBA8 into binary P6 PPM.
pub fn image_encode_ppm(premul_rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let (pp, pl) = ro_slice(premul_rgba);
    encode_image_with(width, height, |op, ol| unsafe {
        vk_image_encode_ppm(pp, pl, width, height, op, ol)
    })
}

// ============================================================================
// 3. MP4 / fMP4 Demuxer (Drop-in replacement for `crate::mp4`)
// ============================================================================

pub mod mp4 {
    use super::{
        Mp4TrackState, ro_slice, rw_slice, thread_enter, vk_mp4_avc, vk_mp4_head,
        vk_mp4_parse_moof, vk_mp4_parse_moov, vk_mp4_sidx,
    };
    use std::collections::HashMap;

    const VMP4_MAGIC: u32 = 0x3450_4D56;
    const MOST_SAMPLES: usize = 8_000_000;

    /// What a track holds, and what its decoder needs to start.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Codec {
        /// H.264, with the stream's parameters and how many bytes the length of a piece takes
        Avc { head: Vec<u8>, len: usize },
        Vp9,
        /// AV1, with the sequence header
        Av1(Vec<u8>),
        Aac(Vec<u8>),
        Opus(Vec<u8>),
        Flac(Vec<u8>),
        Mp3,
        Other(String),
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Track {
        pub id: u32,
        pub video: bool,
        pub codec: Codec,
        /// Ticks in a second
        pub scale: f64,
        pub size: (u32, u32),
        pub rate: u32,
        pub channels: u16,
        /// Quarter turns to the right
        pub turn: u8,
        /// How much later the track starts than its samples say, in seconds
        pub shift: f64,
        pub samples: Vec<Sample>,
        /// Defaults for the samples of later pieces: length, size and flags
        pub defaults: (u32, u32, u32),
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Sample {
        pub at: u64,
        pub size: u32,
        /// When it is decoded and shown, in seconds
        pub dts: f64,
        pub pts: f64,
        pub dur: f64,
        pub key: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Movie {
        pub tracks: Vec<Track>,
        pub duration: f64,
        /// More samples follow in pieces
        pub pieces: bool,
    }

    /// A stretch of bytes passed to MP4 box parsers (matches `src/mp4.rs` `Bits`).
    #[derive(Clone, Copy, Debug)]
    pub struct Bits<'a>(pub &'a [u8]);

    struct WireReader<'a> {
        buf: &'a [u8],
    }

    impl<'a> WireReader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (a, b) = self.buf.split_at_checked(n)?;
            self.buf = b;
            Some(a)
        }
        fn u8(&mut self) -> Option<u8> {
            self.take(1).map(|b| b[0])
        }
        fn u16(&mut self) -> Option<u16> {
            self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
        }
        fn u32(&mut self) -> Option<u32> {
            self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
        fn u64(&mut self) -> Option<u64> {
            self.take(8).map(|b| {
                u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
            })
        }
        fn f64(&mut self) -> Option<f64> {
            self.u64().map(f64::from_bits)
        }
        fn sample(&mut self) -> Option<Sample> {
            let at = self.u64()?;
            let dts = self.f64()?;
            let pts = self.f64()?;
            let dur = self.f64()?;
            let size = self.u32()?;
            let key = self.u32()? != 0;
            Some(Sample { at, size, dts, pts, dur, key })
        }
    }

    /// The name of the box that starts here, the length of its head, and its whole length. `0` means up to the end.
    pub fn head(b: &[u8]) -> Option<([u8; 4], usize, u64)> {
        let mut kind = [0u8; 4];
        let mut sizes = [0u64; 2];
        let (bp, bl) = ro_slice(b);
        let rc = unsafe {
            vk_mp4_head(bp, bl, kind.as_mut_ptr(), kind.len(), sizes.as_mut_ptr(), sizes.len())
        };
        if rc != 1 {
            return None;
        }
        Some((kind, usize::try_from(sizes[0]).ok()?, sizes[1]))
    }

    /// Turns the parameters of H.264 (`avcC`) into Annex-B SPS/PPS bytes and NAL length size.
    pub fn avc(c: Bits<'_>) -> Option<Codec> {
        thread_enter();
        let (cp, cl) = ro_slice(c.0);
        let mut out = vec![0u8; c.0.len().saturating_add(64)];
        let mut nal_len = [0u32; 1];
        let mut rc = unsafe {
            let (op, ol) = rw_slice(&mut out);
            vk_mp4_avc(cp, cl, op, ol, nal_len.as_mut_ptr(), nal_len.len())
        };
        if rc <= -2 {
            let needed = usize::try_from(-rc - 2).ok()?;
            out.resize(needed, 0);
            let (op, ol) = rw_slice(&mut out);
            rc = unsafe { vk_mp4_avc(cp, cl, op, ol, nal_len.as_mut_ptr(), nal_len.len()) };
        }
        if rc < 0 {
            return None;
        }
        let n = usize::try_from(rc).ok()?;
        if n > out.len() {
            return None;
        }
        out.truncate(n);
        Some(Codec::Avc { head: out, len: nal_len[0] as usize })
    }

    /// How long all pieces are together, from a `sidx` box.
    pub fn index(b: Bits<'_>) -> Option<f64> {
        let mut dur = [0.0f64; 1];
        let (bp, bl) = ro_slice(b.0);
        let rc = unsafe { vk_mp4_sidx(bp, bl, dur.as_mut_ptr(), dur.len()) };
        (rc == 1).then_some(dur[0])
    }

    /// Reads a `moov` box via Blood's zero-trust `vk_mp4_parse_moov`.
    pub fn movie(moov: Bits<'_>) -> Option<Movie> {
        thread_enter();
        let (mp, ml) = ro_slice(moov.0);
        let guess = moov.0.len().saturating_mul(3).clamp(4096, 4 << 20);
        let mut wire = vec![0u8; guess];
        let mut rc = unsafe { vk_mp4_parse_moov(mp, ml, wire.as_mut_ptr(), wire.len()) };
        if rc < 0 {
            let needed = usize::try_from(-rc).ok()?;
            wire.resize(needed, 0);
            rc = unsafe { vk_mp4_parse_moov(mp, ml, wire.as_mut_ptr(), wire.len()) };
        }
        if rc <= 0 {
            return None;
        }
        let n = usize::try_from(rc).ok()?;
        let mut r = WireReader { buf: wire.get(..n)? };
        if r.u32()? != VMP4_MAGIC {
            return None;
        }
        let duration = r.f64()?;
        let pieces = r.u8()? != 0;
        r.take(3)?;
        let track_count = r.u32()? as usize;
        let mut tracks = Vec::with_capacity(track_count.min(64));
        for _ in 0..track_count {
            let id = r.u32()?;
            let video = r.u8()? != 0;
            let turn = r.u8()?;
            let channels = r.u16()?;
            let rate = r.u32()?;
            let size_w = r.u32()?;
            let size_h = r.u32()?;
            let scale = r.f64()?;
            let shift = r.f64()?;
            let default_dur = r.u32()?;
            let default_size = r.u32()?;
            let default_flags = r.u32()?;
            let tag = r.u8()?;
            let avc_len = r.u8()? as usize;
            let _ = r.u16()?;
            let extra_len = r.u32()? as usize;
            let extra = r.take(extra_len)?.to_vec();
            let codec = match tag {
                1 => Codec::Avc { head: extra, len: avc_len },
                2 => Codec::Vp9,
                3 => Codec::Av1(extra),
                4 => Codec::Aac(extra),
                5 => Codec::Opus(extra),
                6 => Codec::Flac(extra),
                7 => Codec::Mp3,
                _ => Codec::Other(String::from_utf8_lossy(&extra).into_owned()),
            };
            let sample_count = r.u32()? as usize;
            if sample_count > MOST_SAMPLES || r.buf.len() < sample_count.checked_mul(40)? {
                return None;
            }
            let mut samples = Vec::with_capacity(sample_count);
            for _ in 0..sample_count {
                samples.push(r.sample()?);
            }
            tracks.push(Track {
                id,
                video,
                codec,
                scale,
                size: (size_w, size_h),
                rate,
                channels,
                turn,
                shift,
                samples,
                defaults: (default_dur, default_size, default_flags),
            });
        }
        if !r.buf.is_empty() {
            return None;
        }
        Some(Movie { tracks, duration, pieces })
    }

    /// Reads a `moof` box starting at `from`, updating `next` per-track decode clocks and returning new samples.
    pub fn piece(
        moof: Bits<'_>,
        from: u64,
        tracks: &[Track],
        next: &mut HashMap<u32, u64>,
    ) -> Vec<(u32, Vec<Sample>)> {
        thread_enter();
        if tracks.is_empty() {
            return Vec::new();
        }
        let mut states: Vec<Mp4TrackState> = tracks
            .iter()
            .map(|t| Mp4TrackState {
                id: t.id,
                default_dur: t.defaults.0,
                default_size: t.defaults.1,
                default_flags: t.defaults.2,
                scale: t.scale,
                shift: t.shift,
                next_ticks: *next.get(&t.id).unwrap_or(&0),
            })
            .collect();

        let (mp, ml) = ro_slice(moof.0);
        let guess = moof.0.len().saturating_mul(4).clamp(4096, 4 << 20);
        let mut wire = vec![0u8; guess];
        let mut rc = unsafe {
            let (sp, sl) = rw_slice(&mut states);
            vk_mp4_parse_moof(mp, ml, from, sp, sl, wire.as_mut_ptr(), wire.len())
        };
        if rc < 0 {
            let Ok(needed) = usize::try_from(-rc) else { return Vec::new() };
            wire.resize(needed, 0);
            let (sp, sl) = rw_slice(&mut states);
            rc = unsafe { vk_mp4_parse_moof(mp, ml, from, sp, sl, wire.as_mut_ptr(), wire.len()) };
        }
        let Ok(n) = usize::try_from(rc) else { return Vec::new() };
        let Some(slice) = wire.get(..n) else { return Vec::new() };
        let mut r = WireReader { buf: slice };
        let (Some(groups), Some(_)) = (r.u32(), r.u32()) else { return Vec::new() };
        let mut out = Vec::with_capacity((groups as usize).min(64));
        for _ in 0..groups {
            let (Some(id), Some(count)) = (r.u32(), r.u32()) else { return Vec::new() };
            let count = count as usize;
            if count > MOST_SAMPLES || r.buf.len() < count.saturating_mul(40) {
                return Vec::new();
            }
            let mut samples = Vec::with_capacity(count);
            for _ in 0..count {
                let Some(s) = r.sample() else { return Vec::new() };
                samples.push(s);
            }
            if let Some(st) = states.iter().find(|s| s.id == id) {
                next.insert(id, st.next_ticks);
            }
            out.push((id, samples));
        }
        out
    }
}

// ============================================================================
// 4. Cryptography
// ============================================================================

pub const HASH_SHA1: u32 = 1;
pub const HASH_SHA256: u32 = 2;
pub const HASH_SHA384: u32 = 3;
pub const HASH_SHA512: u32 = 4;
pub const HASH_BLAKE2B_512: u32 = 5;
pub const HASH_BLAKE2S_256: u32 = 6;
pub const HASH_BLAKE3: u32 = 7;

/// Computes a cryptographic digest into `out` (`1`=SHA-1, `2`=SHA-256, `3`=SHA-384, `4`=SHA-512,
/// `5`=BLAKE2b-512, `6`=BLAKE2s-256, `7`=BLAKE3), returning the digest byte length.
pub fn hash_into(kind: u32, data: &[u8], out: &mut [u8]) -> Option<usize> {
    let (dp, dl) = ro_slice(data);
    let (op, ol) = rw_slice(out);
    let rc = unsafe { vk_hash(kind, dp, dl, op, ol) };
    (rc > 0).then_some(rc as usize)
}

/// Computes a cryptographic digest for `kind` in `1..=7` (SHA-1/256/384/512, BLAKE2b-512, BLAKE2s-256, BLAKE3).
pub fn hash(kind: u32, data: &[u8]) -> Option<Vec<u8>> {
    let mut buf = [0u8; 64];
    let n = hash_into(kind, data, &mut buf)?;
    Some(buf[..n].to_vec())
}

/// Computes HMAC into `out` for `kind` in `1..=4` (SHA-1, SHA-256, SHA-384, SHA-512).
pub fn hmac_into(kind: u32, key: &[u8], data: &[u8], out: &mut [u8]) -> Option<usize> {
    let (kp, kl) = ro_slice(key);
    let (dp, dl) = ro_slice(data);
    let (op, ol) = rw_slice(out);
    let rc = unsafe { vk_hmac(kind, kp, kl, dp, dl, op, ol) };
    (rc > 0).then_some(rc as usize)
}

/// Computes HMAC for `kind` in `1..=4` (SHA-1, SHA-256, SHA-384, SHA-512).
pub fn hmac(kind: u32, key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let mut buf = [0u8; 64];
    let n = hmac_into(kind, key, data, &mut buf)?;
    Some(buf[..n].to_vec())
}

/// Zero-allocation AES-128-GCM / AES-256-GCM AEAD writing directly into `out`.
pub fn aes_gcm_into(
    seal: bool,
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    data: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    thread_enter();
    let out_len = if seal {
        data.len().checked_add(16)?
    } else {
        data.len().checked_sub(16)?
    };
    if out.len() < out_len {
        return None;
    }
    let (kp, kl) = ro_slice(key);
    let (np, nl) = ro_slice(nonce);
    let (ap, al) = ro_slice(aad);
    let (dp, dl) = ro_slice(data);
    let (op, ol) = rw_slice(&mut out[..out_len]);
    let rc = unsafe { vk_aes_gcm(seal as u32, kp, kl, np, nl, ap, al, dp, dl, op, ol) };
    (rc >= 0 && rc as usize == out_len).then_some(out_len)
}

/// AES-128-GCM / AES-256-GCM AEAD (`key` = 16 or 32 bytes, `nonce` = 12 bytes, 16-byte tag appended).
pub fn aes_gcm(seal: bool, key: &[u8], nonce: &[u8], aad: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let out_len = if seal {
        data.len().checked_add(16)?
    } else {
        data.len().checked_sub(16)?
    };
    let mut out = vec![0u8; out_len];
    aes_gcm_into(seal, key, nonce, aad, data, &mut out)?;
    Some(out)
}

/// Zero-allocation RFC 8439 ChaCha20-Poly1305 AEAD writing directly into `out`.
pub fn chacha20_poly1305_into(
    seal: bool,
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    data: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let out_len = if seal {
        data.len().checked_add(16)?
    } else {
        data.len().checked_sub(16)?
    };
    if out.len() < out_len {
        return None;
    }
    let (kp, kl) = ro_slice(key);
    let (np, nl) = ro_slice(nonce);
    let (ap, al) = ro_slice(aad);
    let (dp, dl) = ro_slice(data);
    let (op, ol) = rw_slice(&mut out[..out_len]);
    let rc = unsafe { vk_chacha20_poly1305(seal as u32, kp, kl, np, nl, ap, al, dp, dl, op, ol) };
    (rc >= 0 && rc as usize == out_len).then_some(out_len)
}

/// RFC 8439 ChaCha20-Poly1305 AEAD (`key` = 32 bytes, `nonce` = 12 bytes, 16-byte tag appended).
pub fn chacha20_poly1305(
    seal: bool,
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    data: &[u8],
) -> Option<Vec<u8>> {
    let out_len = if seal {
        data.len().checked_add(16)?
    } else {
        data.len().checked_sub(16)?
    };
    let mut out = vec![0u8; out_len];
    chacha20_poly1305_into(seal, key, nonce, aad, data, &mut out)?;
    Some(out)
}

/// Key derivation for `kind` in `1..=4` (SHA-1/256/384/512): PBKDF2-HMAC when `turns > 0`, HKDF when `turns == 0`.
pub fn derive(
    kind: u32,
    key: &[u8],
    salt: &[u8],
    info: &[u8],
    turns: u32,
    len: usize,
) -> Option<Vec<u8>> {
    thread_enter();
    let mut out = vec![0u8; len];
    let (kp, kl) = ro_slice(key);
    let (sp, sl) = ro_slice(salt);
    let (ip, il) = ro_slice(info);
    let (op, ol) = rw_slice(&mut out);
    let rc = unsafe { vk_derive(kind, kp, kl, sp, sl, ip, il, turns, op, ol) };
    (rc >= 0 && rc as usize == len).then_some(out)
}

/// Derives a 32-byte Ed25519 public key from a 32-byte private seed.
pub fn ed25519_public(seed: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    let (sp, sl) = ro_slice(seed);
    let rc = unsafe { vk_ed25519_public(sp, sl, out.as_mut_ptr(), out.len()) };
    (rc == 32).then_some(out)
}

/// Signs `msg` with a 32-byte Ed25519 private seed, returning the 64-byte RFC 8032 signature.
pub fn ed25519_sign(seed: &[u8], msg: &[u8]) -> Option<[u8; 64]> {
    let mut sig = [0u8; 64];
    let (sp, sl) = ro_slice(seed);
    let (mp, ml) = ro_slice(msg);
    let rc = unsafe { vk_ed25519_sign(sp, sl, mp, ml, sig.as_mut_ptr(), sig.len()) };
    (rc == 64).then_some(sig)
}

/// Verifies a 64-byte RFC 8032 Ed25519 signature under a 32-byte public key.
pub fn ed25519_verify(pub_key: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    let (pkp, pkl) = ro_slice(pub_key);
    let (mp, ml) = ro_slice(msg);
    let (sp, sl) = ro_slice(sig);
    unsafe { vk_ed25519_verify(pkp, pkl, mp, ml, sp, sl) == 1 }
}

/// Derives a 32-byte X25519 public key from a 32-byte scalar.
pub fn x25519_public(priv_key: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    let (kp, kl) = ro_slice(priv_key);
    let rc = unsafe { vk_x25519_public(kp, kl, out.as_mut_ptr(), out.len()) };
    (rc == 32).then_some(out)
}

/// Computes an RFC 7748 X25519 shared secret, returning `None` on invalid lengths or low-order points.
pub fn x25519_shared(priv_key: &[u8], peer_pub: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    let (kp, kl) = ro_slice(priv_key);
    let (pp, pl) = ro_slice(peer_pub);
    let rc = unsafe { vk_x25519_shared(kp, kl, pp, pl, out.as_mut_ptr(), out.len()) };
    (rc == 32).then_some(out)
}

/// Constant-time byte slice equality (`timingSafeEqual`).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let (ap, al) = ro_slice(a);
    let (bp, bl) = ro_slice(b);
    unsafe { vk_ct_eq(ap, al, bp, bl) == 1 }
}

// ============================================================================
// 5. Compression, Decompression & Checksums
// ============================================================================

pub const COMPRESS_GZIP: u32 = 1;
pub const COMPRESS_ZLIB: u32 = 2;
pub const COMPRESS_DEFLATE_RAW: u32 = 3;
pub const COMPRESS_BROTLI: u32 = 4;
pub const COMPRESS_ZSTD: u32 = 5;

/// RAII guard ensuring any `std.hot` result buffer handle returned by `vk_compress*` / `vk_decompress*`
/// is always freed via `vk_buf_free` if not consumed by `vk_buf_take`.
struct BufHandleGuard(u64);

impl BufHandleGuard {
    fn take_into(mut self, out: &mut Vec<u8>, expected_len: u64) -> Option<()> {
        let len = usize::try_from(expected_len).ok()?;
        if len == 0 {
            out.clear();
            if self.0 != 0 {
                unsafe { let _ = vk_buf_free(self.0); }
                self.0 = 0;
            }
            return Some(());
        }
        out.resize(len, 0);
        let (op, ol) = rw_slice(out);
        let copied = unsafe { vk_buf_take(self.0, op, ol) };
        if copied >= 0 && copied as usize == len {
            // `vk_buf_take` retired and freed the handle on success.
            self.0 = 0;
            Some(())
        } else {
            None
        }
    }
}

impl Drop for BufHandleGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { let _ = vk_buf_free(self.0); }
        }
    }
}

/// Compresses `input` using `format` (`1`=gzip, `2`=zlib, `3`=deflate-raw, `5`=zstd; `level < 0` uses default).
pub fn compress(format: u32, level: i32, input: &[u8]) -> Option<Vec<u8>> {
    thread_enter();
    let guess = (input.len() / 2).saturating_add(64).clamp(64, 1 << 20);
    let mut out = vec![0u8; guess];
    let mut handle = 0u64;
    let mut actual_len = 0u64;
    let (ip, il) = ro_slice(input);
    let rc = unsafe {
        let (op, ol) = rw_slice(&mut out);
        vk_compress_into(format, level, ip, il, op, ol, &mut handle, &mut actual_len)
    };
    let guard = BufHandleGuard(handle);
    match rc {
        0 => {
            drop(guard);
            let len = usize::try_from(actual_len).ok()?;
            if len > out.len() {
                return None;
            }
            out.truncate(len);
            Some(out)
        }
        1 => {
            guard.take_into(&mut out, actual_len)?;
            Some(out)
        }
        _ => None,
    }
}

/// Decompresses `input` using `format` (`1`=gzip, `2`=zlib, `3`=deflate-raw, `4`=brotli, `5`=zstd).
/// `max_out == 0` applies Blood's 256 MiB safety cap; `max_out > 0` enforces that exact byte limit.
pub fn decompress(format: u32, max_out: u64, input: &[u8]) -> Option<Vec<u8>> {
    thread_enter();
    let mut guess = input.len().saturating_mul(4).clamp(256, 2 << 20);
    if max_out > 0 && let Ok(cap) = usize::try_from(max_out) {
        guess = guess.min(cap);
    }
    let mut out = vec![0u8; guess];
    let mut handle = 0u64;
    let mut actual_len = 0u64;
    let (ip, il) = ro_slice(input);
    let rc = unsafe {
        let (op, ol) = rw_slice(&mut out);
        vk_decompress_into(format, max_out, ip, il, op, ol, &mut handle, &mut actual_len)
    };
    let guard = BufHandleGuard(handle);
    match rc {
        0 => {
            drop(guard);
            let len = usize::try_from(actual_len).ok()?;
            if len > out.len() {
                return None;
            }
            out.truncate(len);
            Some(out)
        }
        1 => {
            guard.take_into(&mut out, actual_len)?;
            Some(out)
        }
        _ => None,
    }
}

/// IEEE 802.3 CRC-32 (`init = 0` for fresh computation; pass previous CRC-32 to chain chunks).
pub fn crc32(init: u32, data: &[u8]) -> u32 {
    let (dp, dl) = ro_slice(data);
    unsafe { vk_crc32(init, dp, dl) }
}

/// RFC 1950 Adler-32 (`init = 1` for fresh computation; pass previous Adler-32 to chain chunks).
pub fn adler32(init: u32, data: &[u8]) -> u32 {
    let (dp, dl) = ro_slice(data);
    unsafe { vk_adler32(init, dp, dl) }
}

// ============================================================================
// 6. Codecs (Base64, Hex), UTS-46 IDNA & DOM LIS Reconciliation
// ============================================================================

/// Node `Buffer.from(s, 'base64' | 'base64url')` forgiving mode.
pub const BASE64_FORGIVING: u32 = 0;
/// WHATWG HTML `atob` browser mode.
pub const BASE64_ATOB: u32 = 1;
/// Strict RFC 4648 standard Base64.
pub const BASE64_STRICT_STD: u32 = 2;
/// Strict RFC 4648 URL-safe Base64url.
pub const BASE64_STRICT_URL: u32 = 3;

/// Exact Base64 encoded byte length for `input_len` bytes.
pub fn base64_encoded_len(input_len: usize, pad: bool) -> usize {
    unsafe { vk_base64_encoded_len(input_len as u64, pad as u32) as usize }
}

/// Zero-allocation Base64 encoder writing directly into `out`.
pub fn base64_encode_into(input: &[u8], url_safe: bool, pad: bool, out: &mut [u8]) -> Option<usize> {
    let len = base64_encoded_len(input.len(), pad);
    if out.len() < len {
        return None;
    }
    if len == 0 {
        return Some(0);
    }
    let (ip, il) = ro_slice(input);
    let (op, ol) = rw_slice(&mut out[..len]);
    let rc = unsafe { vk_base64_encode(ip, il, url_safe as u32, pad as u32, op, ol) };
    (rc >= 0).then_some(rc as usize)
}

/// Encodes `input` into standard (`url_safe = false`) or URL-safe (`url_safe = true`) Base64.
pub fn base64_encode(input: &[u8], url_safe: bool, pad: bool) -> String {
    let len = base64_encoded_len(input.len(), pad);
    if len == 0 {
        return String::new();
    }
    let mut out = vec![0u8; len];
    let n = base64_encode_into(input, url_safe, pad, &mut out).unwrap_or(0);
    out.truncate(n);
    String::from_utf8(out).unwrap_or_default()
}

/// Upper bound on decoded byte length for a Base64 input of `input_len` bytes.
pub const fn base64_max_decoded_len(input_len: usize) -> usize {
    (input_len / 4).saturating_mul(3).saturating_add(3)
}

/// Zero-allocation Base64 decoder writing directly into `out`.
pub fn base64_decode_into(input: &[u8], mode: u32, out: &mut [u8]) -> Option<usize> {
    if input.is_empty() {
        return Some(0);
    }
    let (ip, il) = ro_slice(input);
    let (op, ol) = rw_slice(out);
    let rc = unsafe { vk_base64_decode(ip, il, mode, op, ol) };
    (rc >= 0).then_some(rc as usize)
}

/// Decodes Base64 `input` under `mode` (`BASE64_FORGIVING`, `BASE64_ATOB`, `BASE64_STRICT_STD`, `BASE64_STRICT_URL`).
pub fn base64_decode(input: &[u8], mode: u32) -> Option<Vec<u8>> {
    if input.is_empty() {
        return Some(Vec::new());
    }
    let mut out = vec![0u8; base64_max_decoded_len(input.len())];
    let n = base64_decode_into(input, mode, &mut out)?;
    out.truncate(n);
    Some(out)
}

/// Zero-allocation lowercase hex encoder writing `2 * input.len()` bytes into `out`.
pub fn hex_encode_into(input: &[u8], out: &mut [u8]) -> Option<usize> {
    let len = input.len().checked_mul(2)?;
    if out.len() < len {
        return None;
    }
    if len == 0 {
        return Some(0);
    }
    let (ip, il) = ro_slice(input);
    let (op, ol) = rw_slice(&mut out[..len]);
    let rc = unsafe { vk_hex_encode(ip, il, op, ol) };
    (rc >= 0).then_some(rc as usize)
}

/// Encodes `input` as lowercase hexadecimal ASCII (`2 * input.len()` bytes).
pub fn hex_encode(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let len = input.len().checked_mul(2).expect("hex_encode overflow");
    let mut out = vec![0u8; len];
    let n = hex_encode_into(input, &mut out).unwrap_or(0);
    out.truncate(n);
    String::from_utf8(out).unwrap_or_default()
}

/// Zero-allocation hex decoder writing up to `input.len() / 2` bytes into `out`.
pub fn hex_decode_into(input: &[u8], strict: bool, out: &mut [u8]) -> Option<usize> {
    if strict && (input.len() & 1) != 0 {
        return None;
    }
    let cap = input.len() / 2;
    if out.len() < cap {
        return None;
    }
    if cap == 0 {
        return Some(0);
    }
    let (ip, il) = ro_slice(input);
    let (op, ol) = rw_slice(&mut out[..cap]);
    let rc = unsafe { vk_hex_decode(ip, il, strict as u32, op, ol) };
    (rc >= 0).then_some(rc as usize)
}

/// Decodes hexadecimal ASCII `input` (`strict = false` matches Node `Buffer.from(s, 'hex')` prefix behavior).
pub fn hex_decode(input: &[u8], strict: bool) -> Option<Vec<u8>> {
    if strict && (input.len() & 1) != 0 {
        return None;
    }
    let mut out = vec![0u8; input.len() / 2];
    let n = hex_decode_into(input, strict, &mut out)?;
    out.truncate(n);
    Some(out)
}

/// Packs UTF-16 code units (`u16s`) into Latin-1 bytes (`out`) via Blood 16-wide SIMD, returning `None` if any char > 0xFF.
pub fn u16_pack_latin1(u16s: &[u16], out: &mut [u8]) -> Option<usize> {
    if u16s.is_empty() {
        return Some(0);
    }
    let u16_le: &[u8] = bytemuck::cast_slice(u16s);
    let (ip, il) = ro_slice(u16_le);
    let (op, ol) = rw_slice(out);
    let rc = unsafe { vk_u16le_pack_latin1(ip, il, op, ol) };
    (rc >= 0).then_some(rc as usize)
}

/// Decodes Base64 directly from UTF-16 code units (`u16s`) into `out` using Blood 16-wide SIMD packing + AVX2 Base64.
pub fn base64_decode_u16(u16s: &[u16], mode: u32, scratch: &mut [u8], out: &mut [u8]) -> Option<usize> {
    if u16s.is_empty() {
        return Some(0);
    }
    let u16_le: &[u8] = bytemuck::cast_slice(u16s);
    let (ip, il) = ro_slice(u16_le);
    let (sp, sl) = rw_slice(scratch);
    let (op, ol) = rw_slice(out);
    let rc = unsafe { vk_base64_decode_u16le(ip, il, mode, sp, sl, op, ol) };
    (rc >= 0).then_some(rc as usize)
}

/// Computes the exact UTF-8 byte length of `u16s` (replacing unpaired surrogates with 3-byte `U+FFFD`) via Blood SIMD.
pub fn utf16_utf8_len(u16s: &[u16]) -> usize {
    if u16s.is_empty() {
        return 0;
    }
    let u16_le: &[u8] = bytemuck::cast_slice(u16s);
    let (ip, il) = ro_slice(u16_le);
    unsafe { vk_utf16le_utf8_len(ip, il) as usize }
}

/// Encodes `u16s` directly into `out` as valid UTF-8 (replacing unpaired surrogates with `U+FFFD`) via Blood SIMD.
pub fn utf16_to_utf8(u16s: &[u16], out: &mut [u8]) -> Option<usize> {
    if u16s.is_empty() {
        return Some(0);
    }
    let u16_le: &[u8] = bytemuck::cast_slice(u16s);
    let (ip, il) = ro_slice(u16_le);
    let (op, ol) = rw_slice(out);
    let rc = unsafe { vk_utf16le_to_utf8(ip, il, op, ol) };
    (rc >= 0).then_some(rc as usize)
}

/// UTS-46 IDNA `domainToASCII`. Returns `None` on invalid IDNA domain (Node returns `""` via `.unwrap_or_default()`).
pub fn idna_to_ascii(domain: &str) -> Option<String> {
    if domain.is_empty() {
        return Some(String::new());
    }
    thread_enter();
    let (dp, dl) = ro_slice(domain.as_bytes());
    let mut out = vec![0u8; domain.len().saturating_mul(4).max(64)];
    let mut rc = unsafe { vk_idna_to_ascii(dp, dl, out.as_mut_ptr(), out.len()) };
    if rc <= -2 {
        let needed = usize::try_from(-rc - 1).ok()?;
        out.resize(needed, 0);
        rc = unsafe { vk_idna_to_ascii(dp, dl, out.as_mut_ptr(), out.len()) };
    }
    if rc < 0 {
        return None;
    }
    out.truncate(rc as usize);
    String::from_utf8(out).ok()
}

/// UTS-46 IDNA `domainToUnicode`. Returns `None` on invalid IDNA domain.
pub fn idna_to_unicode(domain: &str) -> Option<String> {
    if domain.is_empty() {
        return Some(String::new());
    }
    thread_enter();
    let (dp, dl) = ro_slice(domain.as_bytes());
    let mut out = vec![0u8; domain.len().saturating_mul(4).max(64)];
    let mut rc = unsafe { vk_idna_to_unicode(dp, dl, out.as_mut_ptr(), out.len()) };
    if rc <= -2 {
        let needed = usize::try_from(-rc - 1).ok()?;
        out.resize(needed, 0);
        rc = unsafe { vk_idna_to_unicode(dp, dl, out.as_mut_ptr(), out.len()) };
    }
    if rc < 0 {
        return None;
    }
    out.truncate(rc as usize);
    String::from_utf8(out).ok()
}

/// Solves Longest Increasing Subsequence for DOM child reconciliation (`stay_flags[i] = 1` if `new_ids[i]` stays in place).
/// Zero heap allocations when `old_ids.len() <= 32 && new_ids.len() <= 32`; `O(N log N)` for larger lists.
pub fn dom_lis(old_ids: &[u32], new_ids: &[u32], stay_flags: &mut [u8]) -> usize {
    if new_ids.len() > 32 || old_ids.len() > 32 {
        thread_enter();
    }
    let (op, ol) = ro_slice(old_ids);
    let (np, nl) = ro_slice(new_ids);
    let (sp, sl) = rw_slice(stay_flags);
    unsafe { vk_dom_lis(op, ol, np, nl, sp, sl) as usize }
}

/// Full DOM child reconciliation solver writing both `stay_new[0..new_ids.len()]` (`1` = stays in LIS)
/// and `keep_old[0..old_ids.len()]` (`1` = still present in `new_ids`, `0` = remove from DOM).
pub fn dom_reconcile(
    old_ids: &[u32],
    new_ids: &[u32],
    stay_new: &mut [u8],
    keep_old: &mut [u8],
) -> usize {
    if new_ids.len() > 32 || old_ids.len() > 32 {
        thread_enter();
    }
    let (op, ol) = ro_slice(old_ids);
    let (np, nl) = ro_slice(new_ids);
    let (sp, sl) = rw_slice(stay_new);
    let (kp, kl) = rw_slice(keep_old);
    unsafe { vk_dom_reconcile(op, ol, np, nl, sp, sl, kp, kl) as usize }
}

// ============================================================================
// 7. JS Module Compiler & Node.js v22 Module Resolver
// ============================================================================

/// Transformed ES module matching `src/module.rs` `Module { body, deps }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsModule {
    pub body: String,
    pub deps: Vec<String>,
}

/// Rewrites dynamic `import(...)` to `__import(...)` in classic scripts, returning `None` if unchanged.
pub fn js_script(code: &str) -> Option<String> {
    if !code.contains("import") {
        return None;
    }
    thread_enter();
    let (cp, cl) = ro_slice(code.as_bytes());
    let mut out = vec![0u8; code.len().saturating_add(64)];
    let mut out_len = [0u64; 1];
    let mut rc = unsafe {
        let (op, ol) = rw_slice(&mut out);
        vk_js_script(cp, cl, op, ol, out_len.as_mut_ptr(), out_len.len())
    };
    if rc == 2 {
        let needed = usize::try_from(out_len[0]).ok()?;
        out.resize(needed, 0);
        let (op, ol) = rw_slice(&mut out);
        rc = unsafe { vk_js_script(cp, cl, op, ol, out_len.as_mut_ptr(), out_len.len()) };
    }
    if rc != 1 {
        return None;
    }
    let n = usize::try_from(out_len[0]).ok()?;
    if n > out.len() {
        return None;
    }
    out.truncate(n);
    String::from_utf8(out).ok()
}

/// Compiles an ES module into a live-binding JSC wrapper function and its specifier list.
pub fn js_module(code: &str) -> Result<JsModule, String> {
    thread_enter();
    let (cp, cl) = ro_slice(code.as_bytes());
    let mut body_buf = vec![0u8; code.len().saturating_add(512)];
    let mut deps_buf = vec![0u8; 256];
    let mut lens = [0u64; 2];
    let mut rc = unsafe {
        let (bp, bl) = rw_slice(&mut body_buf);
        let (dp, dl) = rw_slice(&mut deps_buf);
        vk_js_module(cp, cl, bp, bl, dp, dl, lens.as_mut_ptr(), lens.len())
    };
    if rc == 2 {
        let need_body = usize::try_from(lens[0]).map_err(|_| "module output too large".to_string())?;
        let need_deps = usize::try_from(lens[1]).map_err(|_| "module deps too large".to_string())?;
        body_buf.resize(need_body, 0);
        deps_buf.resize(need_deps, 0);
        let (bp, bl) = rw_slice(&mut body_buf);
        let (dp, dl) = rw_slice(&mut deps_buf);
        rc = unsafe { vk_js_module(cp, cl, bp, bl, dp, dl, lens.as_mut_ptr(), lens.len()) };
    }
    if rc == 1 {
        let body_len = usize::try_from(lens[0]).map_err(|_| "invalid body length".to_string())?;
        let deps_len = usize::try_from(lens[1]).map_err(|_| "invalid deps length".to_string())?;
        if body_len > body_buf.len() || deps_len > deps_buf.len() {
            return Err("truncated module transform buffers".into());
        }
        body_buf.truncate(body_len);
        let body = String::from_utf8(body_buf).map_err(|e| e.to_string())?;
        let deps = if deps_len == 0 {
            Vec::new()
        } else {
            let s = std::str::from_utf8(&deps_buf[..deps_len]).map_err(|e| e.to_string())?;
            s.split('\n').map(String::from).collect()
        };
        Ok(JsModule { body, deps })
    } else {
        let err_len = usize::try_from(lens[0]).unwrap_or(0).min(body_buf.len());
        if err_len == 0 {
            Err("could not be parsed".into())
        } else {
            Err(String::from_utf8_lossy(&body_buf[..err_len]).into_owned())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleFormat {
    Builtin,
    Cjs,
    Esm,
    Json,
}

impl ModuleFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Cjs => "cjs",
            Self::Esm => "esm",
            Self::Json => "json",
        }
    }

    fn from_code(code: u64, builtin: bool) -> Self {
        if builtin {
            return Self::Builtin;
        }
        match code {
            1 => Self::Cjs,
            2 => Self::Esm,
            3 => Self::Json,
            _ => Self::Cjs,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedModule {
    pub builtin: bool,
    pub path: String,
    pub format: ModuleFormat,
}

impl ResolvedModule {
    pub fn kind_str(&self) -> &'static str {
        if self.builtin { "builtin" } else { "file" }
    }
}

/// Resolves a Node.js v22 CommonJS (`is_esm = false`) or ES module (`is_esm = true`) specifier relative to `importer`.
pub fn node_resolve(specifier: &str, importer: &str, is_esm: bool) -> Result<ResolvedModule, String> {
    thread_enter();
    let (sp, sl) = ro_slice(specifier.as_bytes());
    let (ip, il) = ro_slice(importer.as_bytes());
    let mut path_buf = vec![0u8; 512];
    let mut meta = [0u64; 2];
    let mut rc = unsafe {
        let (op, ol) = rw_slice(&mut path_buf);
        vk_node_resolve(sp, sl, ip, il, is_esm as u32, op, ol, meta.as_mut_ptr(), meta.len())
    };
    if rc == 3 {
        let needed = usize::try_from(meta[0]).map_err(|_| "resolved path too long".to_string())?;
        path_buf.resize(needed, 0);
        let (op, ol) = rw_slice(&mut path_buf);
        rc = unsafe {
            vk_node_resolve(sp, sl, ip, il, is_esm as u32, op, ol, meta.as_mut_ptr(), meta.len())
        };
    }
    match rc {
        1 | 2 => {
            let n = usize::try_from(meta[0]).map_err(|_| "invalid resolved path length".to_string())?;
            if n > path_buf.len() {
                return Err("resolved path exceeded buffer".into());
            }
            path_buf.truncate(n);
            let path = String::from_utf8(path_buf).map_err(|e| e.to_string())?;
            let builtin = rc == 1;
            Ok(ResolvedModule {
                builtin,
                path,
                format: ModuleFormat::from_code(meta[1], builtin),
            })
        }
        0 => Err(format!("Cannot find module '{specifier}'")),
        _ => Err(format!("Invalid module resolution request for '{specifier}'")),
    }
}

// ============================================================================
// 8. Pure-Blood SQLite 3 (`pkg/bsqlite`)
// ============================================================================

pub const SQLITE_OK: i32 = 0;
pub const SQLITE_ROW: i32 = 100;
pub const SQLITE_DONE: i32 = 101;

pub const SQLITE_OPEN_READONLY: u32 = 1;
pub const SQLITE_OPEN_READWRITE: u32 = 2;
pub const SQLITE_OPEN_CREATE: u32 = 4;
pub const SQLITE_OPEN_MEMORY: u32 = 0x80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteError {
    pub code: i32,
    pub message: String,
}

impl fmt::Display for SqliteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            write!(f, "SQLite error (code {})", self.code)
        } else {
            f.write_str(&self.message)
        }
    }
}

impl std::error::Error for SqliteError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqliteStep {
    Row,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SqliteType {
    Integer = 1,
    Float = 2,
    Text = 3,
    Blob = 4,
    Null = 5,
}

impl SqliteType {
    pub fn from_code(code: i32) -> Option<Self> {
        match code {
            1 => Some(Self::Integer),
            2 => Some(Self::Float),
            3 => Some(Self::Text),
            4 => Some(Self::Blob),
            5 => Some(Self::Null),
            _ => None,
        }
    }
}

fn sqlite_read_bytes(call: impl Fn(*mut u8, usize, *mut u64) -> i32) -> Result<Vec<u8>, i32> {
    let mut stack = [0u8; 256];
    let mut needed = 0u64;
    let rc = call(stack.as_mut_ptr(), stack.len(), &mut needed);
    if rc != SQLITE_OK {
        return Err(rc);
    }
    let len = usize::try_from(needed).map_err(|_| -1)?;
    if len <= stack.len() {
        return Ok(stack[..len].to_vec());
    }
    let mut heap = vec![0u8; len];
    let mut needed2 = 0u64;
    let rc2 = call(heap.as_mut_ptr(), heap.len(), &mut needed2);
    if rc2 != SQLITE_OK {
        return Err(rc2);
    }
    let len2 = usize::try_from(needed2).unwrap_or(len).min(heap.len());
    heap.truncate(len2);
    Ok(heap)
}

fn sqlite_errmsg_raw(handle: u64) -> String {
    if handle == 0 {
        return String::new();
    }
    match sqlite_read_bytes(|op, ol, need| unsafe { vk_sqlite_errmsg(handle, op, ol, need) }) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(_) => String::new(),
    }
}

/// Safe RAII wrapper around a pure-Blood `bsqlite` database connection handle.
#[derive(Debug)]
pub struct SqliteDb {
    raw: u64,
}

impl SqliteDb {
    /// Opens `:memory:` or a file-backed database (`flags == 0` defaults to `READWRITE | CREATE` with live UTC clock).
    pub fn open(path: &str, flags: u32) -> Result<Self, SqliteError> {
        thread_enter();
        let (pp, pl) = ro_slice(path.as_bytes());
        let mut db_out = 0u64;
        let mut err_buf = [0u8; 512];
        let mut err_len = 0u64;
        let rc = unsafe {
            vk_sqlite_open(
                pp,
                pl,
                flags,
                &mut db_out,
                err_buf.as_mut_ptr(),
                err_buf.len(),
                &mut err_len,
            )
        };
        if rc != SQLITE_OK || db_out == 0 {
            let n = (err_len as usize).min(err_buf.len());
            let message = if n > 0 {
                String::from_utf8_lossy(&err_buf[..n]).into_owned()
            } else {
                format!("failed to open SQLite database '{path}' (code {rc})")
            };
            return Err(SqliteError { code: if rc == 0 { -1 } else { rc }, message });
        }
        Ok(Self { raw: db_out })
    }

    /// Convenience constructor for an isolated in-memory database (`:memory:`).
    pub fn open_memory() -> Result<Self, SqliteError> {
        Self::open(":memory:", 0)
    }

    pub fn raw_handle(&self) -> u64 {
        self.raw
    }

    fn err(&self, code: i32) -> SqliteError {
        SqliteError { code, message: self.errmsg() }
    }

    /// Executes one or more semicolon-separated SQL statements.
    pub fn exec(&self, sql: &str) -> Result<(), SqliteError> {
        thread_enter();
        let (sp, sl) = ro_slice(sql.as_bytes());
        let rc = unsafe { vk_sqlite_exec(self.raw, sp, sl) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Compiles a single SQL statement into a `SqliteStmt`.
    pub fn prepare(&self, sql: &str) -> Result<SqliteStmt, SqliteError> {
        thread_enter();
        let (sp, sl) = ro_slice(sql.as_bytes());
        let mut stmt_out = 0u64;
        let rc = unsafe { vk_sqlite_prepare(self.raw, sp, sl, &mut stmt_out) };
        if rc == SQLITE_OK && stmt_out != 0 {
            Ok(SqliteStmt { raw: stmt_out })
        } else {
            Err(self.err(if rc == 0 { -1 } else { rc }))
        }
    }

    /// Rows modified by the most recent DML statement on this connection.
    pub fn changes(&self) -> i64 {
        unsafe { vk_sqlite_changes(self.raw) }
    }

    /// Cumulative rows modified since this connection was opened.
    pub fn total_changes(&self) -> i64 {
        unsafe { vk_sqlite_total_changes(self.raw) }
    }

    /// Rowid of the most recent successful `INSERT` into a rowid table.
    pub fn last_insert_rowid(&self) -> i64 {
        unsafe { vk_sqlite_last_insert_rowid(self.raw) }
    }

    /// Returns `true` when in autocommit mode, `false` when inside an active transaction.
    pub fn autocommit(&self) -> Result<bool, SqliteError> {
        let rc = unsafe { vk_sqlite_autocommit(self.raw) };
        if rc < 0 { Err(self.err(rc)) } else { Ok(rc != 0) }
    }

    /// Last error diagnostic message associated with this database connection.
    pub fn errmsg(&self) -> String {
        sqlite_errmsg_raw(self.raw)
    }

    /// Enables or disables the live UTC wall clock on this database connection.
    pub fn set_real_clock(&self, enabled: bool) -> Result<(), SqliteError> {
        let rc = unsafe { vk_sqlite_set_real_clock(self.raw, enabled as u32) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Pins this database connection to an explicit UTC timestamp (`wall_ns`) and timezone offset (`zone_offset_s`).
    pub fn set_clock_ns(&self, wall_ns: i64, zone_offset_s: i32) -> Result<(), SqliteError> {
        let rc = unsafe { vk_sqlite_set_clock_ns(self.raw, wall_ns, zone_offset_s) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Explicitly closes the database connection (returns `Err` e.g. `ABI_BUSY` `-5` if unfinalized statements remain).
    pub fn close(mut self) -> Result<(), SqliteError> {
        if self.raw == 0 {
            return Ok(());
        }
        thread_enter();
        let rc = unsafe { vk_sqlite_close(self.raw) };
        if rc == SQLITE_OK {
            self.raw = 0;
            Ok(())
        } else {
            let err = self.err(rc);
            self.raw = 0;
            Err(err)
        }
    }
}

impl Drop for SqliteDb {
    fn drop(&mut self) {
        if self.raw != 0 {
            thread_enter();
            unsafe { let _ = vk_sqlite_close(self.raw); }
            self.raw = 0;
        }
    }
}

/// Safe RAII wrapper around a compiled `bsqlite` prepared statement handle.
#[derive(Debug)]
pub struct SqliteStmt {
    raw: u64,
}

impl SqliteStmt {
    pub fn raw_handle(&self) -> u64 {
        self.raw
    }

    fn err(&self, code: i32) -> SqliteError {
        SqliteError { code, message: self.errmsg() }
    }

    /// Returns the 1-based parameter slot count (`0..=N`).
    pub fn param_count(&self) -> Result<usize, SqliteError> {
        let rc = unsafe { vk_sqlite_param_count(self.raw) };
        if rc < 0 { Err(self.err(rc)) } else { Ok(rc as usize) }
    }

    /// Resolves a named parameter (`:k`, `$k`, `@k`, `?1`, or bare `k`) to its 1-based index, or `None` if absent.
    pub fn param_index(&self, name: &str) -> Result<Option<u32>, SqliteError> {
        let (np, nl) = ro_slice(name.as_bytes());
        let rc = unsafe { vk_sqlite_param_index(self.raw, np, nl) };
        if rc < 0 {
            Err(self.err(rc))
        } else if rc == 0 {
            Ok(None)
        } else {
            Ok(Some(rc as u32))
        }
    }

    /// Returns the canonical parameter name (e.g. `":id"`, `"$label"`) for 1-based `index`, or `None` if positional `?`.
    pub fn param_name(&self, index: u32) -> Result<Option<String>, SqliteError> {
        let bytes = sqlite_read_bytes(|op, ol, need| unsafe {
            vk_sqlite_param_name(self.raw, index, op, ol, need)
        })
        .map_err(|rc| self.err(rc))?;
        if bytes.is_empty() {
            Ok(None)
        } else {
            Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
        }
    }

    /// Binds SQL `NULL` to 1-based parameter `index`.
    pub fn bind_null(&self, index: u32) -> Result<(), SqliteError> {
        let rc = unsafe { vk_sqlite_bind_null(self.raw, index) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Binds a 64-bit signed integer to 1-based parameter `index`.
    pub fn bind_int(&self, index: u32, val: i64) -> Result<(), SqliteError> {
        let rc = unsafe { vk_sqlite_bind_int(self.raw, index, val) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Binds an IEEE-754 `f64` to 1-based parameter `index`.
    pub fn bind_double(&self, index: u32, val: f64) -> Result<(), SqliteError> {
        let rc = unsafe { vk_sqlite_bind_double(self.raw, index, val) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Binds a UTF-8 string slice to 1-based parameter `index`.
    pub fn bind_text(&self, index: u32, val: &str) -> Result<(), SqliteError> {
        let (vp, vl) = ro_slice(val.as_bytes());
        let rc = unsafe { vk_sqlite_bind_text(self.raw, index, vp, vl) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Binds a raw byte slice (`BLOB`) to 1-based parameter `index`.
    pub fn bind_blob(&self, index: u32, val: &[u8]) -> Result<(), SqliteError> {
        let (vp, vl) = ro_slice(val);
        let rc = unsafe { vk_sqlite_bind_blob(self.raw, index, vp, vl) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Advances the prepared statement by one row (`SqliteStep::Row` or `SqliteStep::Done`).
    pub fn step(&self) -> Result<SqliteStep, SqliteError> {
        thread_enter();
        let rc = unsafe { vk_sqlite_step(self.raw) };
        match rc {
            SQLITE_ROW => Ok(SqliteStep::Row),
            SQLITE_DONE => Ok(SqliteStep::Done),
            _ => Err(self.err(rc)),
        }
    }

    /// Resets the statement cursor back to its initial state while preserving bound parameters.
    pub fn reset(&self) -> Result<(), SqliteError> {
        thread_enter();
        let rc = unsafe { vk_sqlite_reset(self.raw) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Resets all bound parameter slots back to `NULL`.
    pub fn clear_bindings(&self) -> Result<(), SqliteError> {
        let rc = unsafe { vk_sqlite_clear_bindings(self.raw) };
        if rc == SQLITE_OK { Ok(()) } else { Err(self.err(rc)) }
    }

    /// Number of result columns produced by this statement.
    pub fn column_count(&self) -> Result<usize, SqliteError> {
        let rc = unsafe { vk_sqlite_column_count(self.raw) };
        if rc < 0 { Err(self.err(rc)) } else { Ok(rc as usize) }
    }

    /// Storage class of 0-based result column `col` on the current row.
    pub fn column_type(&self, col: u32) -> Result<SqliteType, SqliteError> {
        let rc = unsafe { vk_sqlite_column_type(self.raw, col) };
        SqliteType::from_code(rc).ok_or_else(|| self.err(rc))
    }

    /// Name of 0-based result column `col`.
    pub fn column_name(&self, col: u32) -> Result<String, SqliteError> {
        let bytes = sqlite_read_bytes(|op, ol, need| unsafe {
            vk_sqlite_column_name(self.raw, col, op, ol, need)
        })
        .map_err(|rc| self.err(rc))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Reads 0-based result column `col` as `i64`.
    pub fn column_int(&self, col: u32) -> i64 {
        unsafe { vk_sqlite_column_int(self.raw, col) }
    }

    /// Reads 0-based result column `col` as `f64`.
    pub fn column_double(&self, col: u32) -> f64 {
        unsafe { vk_sqlite_column_double(self.raw, col) }
    }

    /// Reads 0-based result column `col` as a UTF-8 `String`.
    pub fn column_text(&self, col: u32) -> Result<String, SqliteError> {
        let bytes = sqlite_read_bytes(|op, ol, need| unsafe {
            vk_sqlite_column_text(self.raw, col, op, ol, need)
        })
        .map_err(|rc| self.err(rc))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Reads 0-based result column `col` as raw `BLOB` bytes.
    pub fn column_blob(&self, col: u32) -> Result<Vec<u8>, SqliteError> {
        sqlite_read_bytes(|op, ol, need| unsafe {
            vk_sqlite_column_blob(self.raw, col, op, ol, need)
        })
        .map_err(|rc| self.err(rc))
    }

    /// Original SQL source text of this prepared statement (`StatementSync.prototype.sourceSQL`).
    pub fn stmt_sql(&self) -> Result<String, SqliteError> {
        let bytes = sqlite_read_bytes(|op, ol, need| unsafe {
            vk_sqlite_stmt_sql(self.raw, op, ol, need)
        })
        .map_err(|rc| self.err(rc))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Last error diagnostic message associated with this statement.
    pub fn errmsg(&self) -> String {
        sqlite_errmsg_raw(self.raw)
    }

    /// Explicitly finalizes and frees this prepared statement.
    pub fn finalize(mut self) -> Result<(), SqliteError> {
        if self.raw == 0 {
            return Ok(());
        }
        thread_enter();
        let rc = unsafe { vk_sqlite_finalize(self.raw) };
        let handle = self.raw;
        self.raw = 0;
        if rc == SQLITE_OK {
            Ok(())
        } else {
            Err(SqliteError { code: rc, message: sqlite_errmsg_raw(handle) })
        }
    }
}

impl Drop for SqliteStmt {
    fn drop(&mut self) {
        if self.raw != 0 {
            thread_enter();
            unsafe { let _ = vk_sqlite_finalize(self.raw); }
            self.raw = 0;
        }
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn pixels_premul_unpremul_and_rgba_to_rgb() {
        let all: Vec<u8> = (0..=65535u32)
            .flat_map(|n| [n as u8, 255 - n as u8, n as u8 / 3, (n >> 8) as u8])
            .collect();

        // premultiply_in_place matches premultiply_row
        let mut row_out = vec![0u8; all.len()];
        premultiply_row(&all, &mut row_out);
        let mut in_place = all.clone();
        premultiply_in_place(&mut in_place);
        assert_eq!(row_out, in_place);

        // unpremultiply_row & unpremultiply_in_place match canvas::read across all 65,536 (c, a) pairs
        let mut un_row = vec![0u8; all.len()];
        unpremultiply_row(&all, &mut un_row);
        let mut un_ip = all.clone();
        unpremultiply_in_place(&mut un_ip);
        assert_eq!(un_row, un_ip);
        for (o, f) in un_row.as_chunks::<4>().0.iter().zip(all.as_chunks::<4>().0) {
            let expected = match f[3] {
                255 => *f,
                0 => [0; 4],
                a => {
                    let u = |v: u8| ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                    [u(f[0]), u(f[1]), u(f[2]), a]
                }
            };
            assert_eq!(*o, expected);
        }

        // rgba_to_rgb across odd/SIMD widths
        for n_px in [0usize, 1, 7, 8, 15, 16, 63] {
            let src = &all[..n_px * 4];
            let mut rgb = vec![0u8; n_px * 3];
            rgba_to_rgb(src, &mut rgb);
            let want: Vec<u8> = src.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            assert_eq!(rgb, want);
        }
    }

    #[test]
    fn images_and_svg_probe_decode_encode() {
        let (w, h) = (12u32, 10u32);
        let mut premul = Vec::with_capacity((w * h * 4) as usize);
        for i in 0..(w * h) {
            let a = match i % 4 {
                0 => 255u8,
                1 => 0u8,
                2 => 128u8,
                _ => 64u8,
            };
            let r = if a == 0 { 0 } else { ((i * 29) & 0xFF) as u8 };
            let g = if a == 0 { 0 } else { ((i * 53) & 0xFF) as u8 };
            let b = if a == 0 { 0 } else { ((i * 97) & 0xFF) as u8 };
            premul.extend_from_slice(&[r, g, b, a]);
        }
        premultiply_in_place(&mut premul);

        // PNG lossless roundtrip
        let png = image_encode_png(&premul, w, h).expect("png encode");
        let info = image_inspect(&png, 0).expect("png inspect");
        assert_eq!((info.format, info.width, info.height, info.has_alpha), (ImageFormat::Png, w, h, true));
        let dec = image_decode_premul(&png, 0).expect("png decode");
        assert_eq!(dec.pixels, premul);

        // WebP lossless roundtrip
        let webp = image_encode_webp(&premul, w, h).expect("webp encode");
        let dec_webp = image_decode_premul(&webp, 0).expect("webp decode");
        assert_eq!((dec_webp.format, dec_webp.width, dec_webp.height), (ImageFormat::Webp, w, h));
        assert_eq!(dec_webp.pixels, premul);

        // JPEG encode + decode
        let jpeg = image_encode_jpeg(&premul, w, h, 92).expect("jpeg encode");
        let info_jpg = image_inspect(&jpeg, 0).expect("jpeg inspect");
        assert_eq!((info_jpg.format, info_jpg.width, info_jpg.height), (ImageFormat::Jpeg, w, h));
        let dec_jpg = image_decode_premul(&jpeg, 0).expect("jpeg decode");
        assert_eq!(dec_jpg.pixels.len(), (w * h * 4) as usize);

        // SVG 1.1 probe + premultiplied rasterization, and HTML/garbage rejection
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="12"><rect width="16" height="12" fill="red"/></svg>"#;
        let svg_info = image_inspect(svg, 0).expect("svg inspect");
        assert_eq!((svg_info.format, svg_info.width, svg_info.height), (ImageFormat::Svg, 16, 12));
        let svg_dec = image_decode_premul(svg, 0).expect("svg decode");
        assert_eq!(&svg_dec.pixels[0..4], &[255, 0, 0, 255]);
        assert!(image_inspect(b"<html><body>not svg</body></html>", 0).is_err());
    }

    #[test]
    fn mp4_and_fmp4_demuxer_matches_reference() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media");

        // 1. Progressive H.264 + AAC (`a.mp4`)
        let a_bytes = std::fs::read(base.join("a.mp4")).expect("read a.mp4");
        let mut at = 0usize;
        let mut parsed_a = None;
        while at < a_bytes.len() {
            let (kind, hlen, sz) = mp4::head(&a_bytes[at..]).expect("box head");
            let step = if sz == 0 { a_bytes.len() - at } else { sz as usize };
            if &kind == b"moov" {
                parsed_a = mp4::movie(mp4::Bits(&a_bytes[at + hlen..at + step]));
                break;
            }
            at += step;
        }
        let m = parsed_a.expect("parse a.mp4 moov");
        assert!(!m.pieces);
        assert_eq!(m.tracks.len(), 2);
        assert_eq!(m.duration.to_bits(), 0x4008_0000_0000_0000);
        assert_eq!(m.tracks[0].size, (320, 180));
        assert_eq!(m.tracks[0].samples.len(), 75);
        assert!(matches!(m.tracks[0].codec, mp4::Codec::Avc { ref head, len: 4 } if head.len() == 39));

        // 2. Fragmented MP4 (`frag.mp4`) with `moov` + `moof` pieces
        let f_bytes = std::fs::read(base.join("frag.mp4")).expect("read frag.mp4");
        let mut pos = 0usize;
        let mut fm: Option<mp4::Movie> = None;
        let mut clock = std::collections::HashMap::new();
        let mut frag_samples = 0usize;
        while pos < f_bytes.len() {
            let Some((kind, hlen, sz)) = mp4::head(&f_bytes[pos..]) else { break };
            let step = if sz == 0 { f_bytes.len() - pos } else { sz as usize };
            let body = &f_bytes[pos + hlen..pos + step];
            match &kind {
                b"moov" => fm = mp4::movie(mp4::Bits(body)),
                b"moof" => {
                    let movie = fm.as_ref().expect("moov before moof");
                    for (_id, s) in mp4::piece(mp4::Bits(body), pos as u64, &movie.tracks, &mut clock) {
                        frag_samples += s.len();
                    }
                }
                _ => {}
            }
            pos += step;
        }
        assert!(fm.as_ref().is_some_and(|m| m.pieces));
        assert!(frag_samples > 0);
    }

    #[test]
    fn crypto_hashes_hmac_aead_kdf_curves_and_ct_eq() {
        // SHA-256("abc") & BLAKE3("")
        assert_eq!(
            hex_encode(&hash(HASH_SHA256, b"abc").unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex_encode(&hash(HASH_BLAKE3, b"").unwrap()),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(hash(HASH_SHA1, b"abc").unwrap().len(), 20);
        assert_eq!(hash(HASH_SHA384, b"abc").unwrap().len(), 48);
        assert_eq!(hash(HASH_SHA512, b"abc").unwrap().len(), 64);
        assert_eq!(hash(HASH_BLAKE2B_512, b"abc").unwrap().len(), 64);
        assert_eq!(hash(HASH_BLAKE2S_256, b"abc").unwrap().len(), 32);
        assert!(hash(99, b"abc").is_none());

        // HMAC-SHA-256 RFC 4231 Test Case 2
        assert_eq!(
            hex_encode(&hmac(HASH_SHA256, b"Jefe", b"what do ya want for nothing?").unwrap()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );

        // AES-256-GCM & ChaCha20-Poly1305 seal/open + tamper rejection
        let key = [0x42u8; 32];
        let iv = [0x07u8; 12];
        let aad = b"header-aad";
        let plain = b"pure-Blood AEAD payload";
        let mut ct = aes_gcm(true, &key, &iv, aad, plain).expect("aes seal");
        assert_eq!(aes_gcm(false, &key, &iv, aad, &ct).as_deref(), Some(&plain[..]));
        ct[0] ^= 1;
        assert!(aes_gcm(false, &key, &iv, aad, &ct).is_none());

        let mut cct = chacha20_poly1305(true, &key, &iv, aad, plain).expect("chacha seal");
        assert_eq!(chacha20_poly1305(false, &key, &iv, aad, &cct).as_deref(), Some(&plain[..]));
        cct[3] ^= 0x80;
        assert!(chacha20_poly1305(false, &key, &iv, aad, &cct).is_none());

        // PBKDF2 & HKDF
        let pbkdf2 = derive(HASH_SHA256, b"password", b"salt", b"", 1000, 32).expect("pbkdf2");
        assert_eq!(pbkdf2.len(), 32);
        let hkdf = derive(HASH_SHA256, b"ikm", b"salt", b"info", 0, 42).expect("hkdf");
        assert_eq!(hkdf.len(), 42);

        // Ed25519 sign/verify
        let seed = [0x11u8; 32];
        let pk = ed25519_public(&seed).expect("ed25519 pub");
        let sig = ed25519_sign(&seed, b"hello ed25519").expect("ed25519 sign");
        assert!(ed25519_verify(&pk, b"hello ed25519", &sig));
        assert!(!ed25519_verify(&pk, b"tampered", &sig));

        // X25519 key agreement
        let alice_sk = [0x21u8; 32];
        let bob_sk = [0x53u8; 32];
        let alice_pk = x25519_public(&alice_sk).unwrap();
        let bob_pk = x25519_public(&bob_sk).unwrap();
        assert_eq!(
            x25519_shared(&alice_sk, &bob_pk).unwrap(),
            x25519_shared(&bob_sk, &alice_pk).unwrap()
        );

        assert!(ct_eq(b"same-secret", b"same-secret"));
        assert!(!ct_eq(b"same-secret", b"diff-secret"));
    }

    #[test]
    fn compression_spill_handles_and_checksums() {
        // Large 128 KiB payload exercises `vk_decompress_into` handle spill + `vk_buf_take` cleanup
        let payload: Vec<u8> = (0..131_072usize).map(|i| ((i * 31) % 97 + 32) as u8).collect();
        for fmt in [COMPRESS_GZIP, COMPRESS_ZLIB, COMPRESS_DEFLATE_RAW, COMPRESS_ZSTD] {
            let enc = compress(fmt, -1, &payload).expect("compress");
            let dec = decompress(fmt, 0, &enc).expect("decompress");
            assert_eq!(dec, payload);
            // Zip-bomb limit enforcement
            assert!(decompress(fmt, 1024, &enc).is_none());
        }

        // RFC 7932 Brotli vector
        let br = hex_decode(
            b"0b128048656c6c6f2c205665696e2042726f746c69204465636f6d70726573736f722120f09f9a8003",
            true,
        )
        .unwrap();
        let br_dec = decompress(COMPRESS_BROTLI, 0, &br).expect("brotli decompress");
        assert_eq!(std::str::from_utf8(&br_dec).unwrap(), "Hello, Vein Brotli Decompressor! 🚀");

        // IEEE 802.3 CRC-32 ("123456789" -> 0xCBF43926) & Adler-32 ("Wikipedia" -> 0x11E60398)
        let c1 = crc32(0, b"1234");
        assert_eq!(crc32(c1, b"56789"), 0xCBF4_3926);
        assert_eq!(adler32(1, b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn codecs_idna_and_dom_lis() {
        let raw = [0x61u8, 0x62, 0x63, 0xfb, 0xff];
        assert_eq!(base64_encode(&raw, false, true), "YWJj+/8=");
        assert_eq!(base64_encode(&raw, true, false), "YWJj-_8");
        assert_eq!(base64_decode(b"YWJj+/8=", BASE64_ATOB).unwrap(), raw);
        assert_eq!(base64_decode(b"YWJj-_8", BASE64_STRICT_URL).unwrap(), raw);
        assert!(base64_decode(b"YWJj-_8", BASE64_ATOB).is_none());

        assert_eq!(hex_encode(&[0xde, 0xad, 0xbe, 0xef]), "deadbeef");
        assert_eq!(hex_decode(b"DEADbeefZZ", false).unwrap(), vec![0xde, 0xad, 0xbe, 0xef]);
        assert!(hex_decode(b"DEADbeefZZ", true).is_none());

        assert_eq!(idna_to_ascii("münchen.de").as_deref(), Some("xn--mnchen-3ya.de"));
        assert_eq!(idna_to_unicode("xn--mnchen-3ya.de").as_deref(), Some("münchen.de"));

        let old_ids = [10u32, 20, 30, 40, 50];
        let new_ids = [40u32, 10, 30, 50, 99];
        let mut stay = [0u8; 5];
        let mut keep = [0u8; 5];
        let lis = dom_reconcile(&old_ids, &new_ids, &mut stay, &mut keep);
        assert_eq!(lis, 3); // [10, 30, 50]
        assert_eq!(stay, [0, 1, 1, 1, 0]);
        assert_eq!(keep, [1, 0, 1, 1, 1]);
    }

    #[test]
    fn js_module_and_node_resolve_contracts() {
        assert_eq!(js_script("const x = 'import(1)';"), None);
        assert_eq!(js_script("import('./a.mjs')").as_deref(), Some("__import('./a.mjs')"));

        let standalone = js_module("export const answer = 42;").expect("standalone module");
        assert!(standalone.deps.is_empty());
        assert!(standalone.body.contains("__e(\"answer\",()=>answer);"));

        let m = js_module(
            "import d, {a as b, c} from './x'; import * as n from 'y'; export {b, k as default}; export * from 'z'; let k = {b, q: c}; b(1); { let c = 2; c } c`t`; n.z(import.meta.url); await import('w')",
        )
        .expect("complex module");
        assert_eq!(m.deps, vec!["./x", "y", "z"]);
        assert!(m.body.starts_with("(async function("));
        for part in [
            "{b:__d[0][\"a\"], q: __d[0][\"c\"]}",
            "(0,__d[0][\"a\"])(1)",
            "{ let c = 2; c }",
            "(0,__d[0][\"c\"])`t`",
            "__d[1].z(__meta.url)",
            "__import('w')",
        ] {
            assert!(m.body.contains(part), "missing {part} in {}", m.body);
        }
        assert!(js_module("export default_;").is_err());

        // Node resolver: builtins + real `tests/node` package fixtures
        let b_cjs = node_resolve("fs", "/tmp/app.js", false).expect("cjs fs");
        assert!(b_cjs.builtin && b_cjs.path == "fs" && b_cjs.format == ModuleFormat::Builtin);
        let b_esm = node_resolve("fs", "/tmp/app.mjs", true).expect("esm fs");
        assert!(b_esm.builtin && b_esm.path == "node:fs");

        let node_suite = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/node/03_cjs_modules.cjs");
        if node_suite.exists() {
            let imp = node_suite.to_str().unwrap();
            let scoped_cjs = node_resolve("@scope/pkg", imp, false).expect("resolve @scope/pkg cjs");
            assert!(!scoped_cjs.builtin && scoped_cjs.format == ModuleFormat::Cjs);
            assert!(scoped_cjs.path.ends_with("@scope/pkg/index.cjs"));

            let scoped_esm = node_resolve("@scope/pkg", imp, true).expect("resolve @scope/pkg esm");
            assert!(!scoped_esm.builtin && scoped_esm.format == ModuleFormat::Esm);
            assert!(scoped_esm.path.ends_with("@scope/pkg/index.mjs"));
        }
    }

    #[test]
    fn sqlite_memory_and_file_lifecycle() {
        let db = SqliteDb::open_memory().expect("open :memory:");
        assert!(db.autocommit().unwrap());
        db.exec("CREATE TABLE kv (id INTEGER PRIMARY KEY, k TEXT, v REAL, raw BLOB, empty TEXT);")
            .expect("create table");

        let stmt = db
            .prepare("INSERT INTO kv (id, k, v, raw, empty) VALUES (:id, $k, ?, :raw, ?)")
            .expect("prepare insert");
        assert_eq!(stmt.param_count().unwrap(), 5);
        assert_eq!(stmt.param_index(":id").unwrap(), Some(1));
        assert_eq!(stmt.param_index("id").unwrap(), Some(1));
        assert_eq!(stmt.param_index("k").unwrap(), Some(2));
        assert_eq!(stmt.param_index("missing").unwrap(), None);
        assert_eq!(stmt.param_name(2).unwrap().as_deref(), Some("$k"));
        assert_eq!(stmt.param_name(3).unwrap(), None);
        assert!(stmt.stmt_sql().unwrap().starts_with("INSERT INTO kv"));

        let big_id = 9_007_199_254_740_993i64;
        stmt.bind_int(1, big_id).unwrap();
        stmt.bind_text(2, "vein 🚀").unwrap();
        stmt.bind_double(3, 2.718281828).unwrap();
        stmt.bind_blob(4, &[0x00, 0xCA, 0xFE, 0x00]).unwrap();
        stmt.bind_null(5).unwrap();
        assert_eq!(stmt.step().unwrap(), SqliteStep::Done);
        assert_eq!(db.changes(), 1);
        assert_eq!(db.total_changes(), 1);
        assert_eq!(db.last_insert_rowid(), big_id);
        stmt.reset().unwrap();
        stmt.clear_bindings().unwrap();
        stmt.finalize().unwrap();

        let sel = db.prepare("SELECT id, k, v, raw, empty FROM kv").expect("prepare select");
        assert_eq!(sel.column_count().unwrap(), 5);
        assert_eq!(sel.column_name(1).unwrap(), "k");
        assert_eq!(sel.step().unwrap(), SqliteStep::Row);
        assert_eq!(sel.column_type(0).unwrap(), SqliteType::Integer);
        assert_eq!(sel.column_int(0), big_id);
        assert_eq!(sel.column_type(1).unwrap(), SqliteType::Text);
        assert_eq!(sel.column_text(1).unwrap(), "vein 🚀");
        assert_eq!(sel.column_type(2).unwrap(), SqliteType::Float);
        assert!((sel.column_double(2) - 2.718281828).abs() < 1e-9);
        assert_eq!(sel.column_type(3).unwrap(), SqliteType::Blob);
        assert_eq!(sel.column_blob(3).unwrap(), vec![0x00, 0xCA, 0xFE, 0x00]);
        assert_eq!(sel.column_type(4).unwrap(), SqliteType::Null);
        assert_eq!(sel.step().unwrap(), SqliteStep::Done);
        drop(sel);

        db.close().expect("clean close");
    }

    #[test]
    fn multithreaded_foreign_worker_threads() {
        let handles: Vec<_> = (0..6u32)
            .map(|tid| {
                std::thread::spawn(move || {
                    let msg = format!("worker-{tid}-payload");
                    let gz = compress(COMPRESS_GZIP, -1, msg.as_bytes()).unwrap();
                    assert_eq!(decompress(COMPRESS_GZIP, 0, &gz).unwrap(), msg.as_bytes());

                    let db = SqliteDb::open_memory().unwrap();
                    db.exec("CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (7);").unwrap();
                    let st = db.prepare("SELECT x FROM t").unwrap();
                    assert_eq!(st.step().unwrap(), SqliteStep::Row);
                    assert_eq!(st.column_int(0), 7);
                    drop(st);
                    db.close().unwrap();

                    let m = js_module("import x from './dep'; export default x;").unwrap();
                    assert_eq!(m.deps, vec!["./dep"]);
                })
            })
            .collect();
        for h in handles {
            h.join().expect("worker thread panicked or trapped");
        }
    }
}
