//! C ABI for the C++ shim (declared in shim/cursorblur.h). Every entry point catches panics: a panic must never unwind into
//! the compositor. A null engine pointer is treated as "nothing to do".

use crate::{BlurCopy, Cursor, Engine, Rect, Settings};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

/// # Safety
/// `e` must be null or a pointer from `cb_engine_new` that has not been freed.
unsafe fn engine<'a>(e: *mut Engine) -> Option<&'a mut Engine> {
    e.as_mut()
}

#[no_mangle]
pub extern "C" fn cb_engine_new() -> *mut Engine {
    guard(std::ptr::null_mut(), || Box::into_raw(Box::new(Engine::new())))
}

/// # Safety
/// `e` must be null or a pointer from `cb_engine_new`, freed only once.
#[no_mangle]
pub unsafe extern "C" fn cb_engine_free(e: *mut Engine) {
    if !e.is_null() {
        guard((), || drop(Box::from_raw(e)));
    }
}

/// # Safety
/// See `engine`.
#[no_mangle]
pub unsafe extern "C" fn cb_set_settings(e: *mut Engine, s: Settings) {
    guard((), || {
        if let Some(e) = engine(e) {
            e.set_settings(s)
        }
    })
}

/// # Safety
/// See `engine`.
#[no_mangle]
pub unsafe extern "C" fn cb_toggle(e: *mut Engine) -> bool {
    guard(false, || engine(e).map(|e| e.toggle()).unwrap_or(false))
}

/// # Safety
/// See `engine`.
#[no_mangle]
pub unsafe extern "C" fn cb_enabled(e: *mut Engine) -> bool {
    guard(false, || engine(e).map(|e| e.enabled()).unwrap_or(false))
}

/// # Safety
/// See `engine`.
#[no_mangle]
pub unsafe extern "C" fn cb_clear(e: *mut Engine) {
    guard((), || {
        if let Some(e) = engine(e) {
            e.clear()
        }
    })
}

/// # Safety
/// See `engine`.
#[no_mangle]
pub unsafe extern "C" fn cb_on_move(e: *mut Engine, monitor: i64, x: f64, y: f64, now_ms: f64, mon_w: f64, mon_h: f64, px_per_cm: f64) -> bool {
    guard(false, || engine(e).map(|e| e.on_move(monitor, x, y, now_ms, mon_w, mon_h, px_per_cm)).unwrap_or(false))
}

/// # Safety
/// See `engine`; `cur` and `out` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn cb_trail_bounds(e: *mut Engine, cur: *const Cursor, out: *mut Rect) -> bool {
    guard(false, || {
        let (Some(e), Some(cur), Some(out)) = (engine(e), cur.as_ref(), out.as_mut()) else { return false };
        match e.trail_bounds(cur) {
            Some(r) => {
                *out = r;
                true
            }
            None => false,
        }
    })
}

/// # Safety
/// See `engine`; `cur` and `bounds` must be valid pointers and `out` must point to `cap` writable copies.
#[no_mangle]
pub unsafe extern "C" fn cb_frame(
    e: *mut Engine,
    monitor: i64,
    now_ms: f64,
    px_per_cm: f64,
    cur: *const Cursor,
    out: *mut BlurCopy,
    cap: usize,
    bounds: *mut Rect,
) -> usize {
    guard(0, || {
        let (Some(e), Some(cur), Some(bounds)) = (engine(e), cur.as_ref(), bounds.as_mut()) else { return 0 };
        if out.is_null() || cap == 0 {
            return 0;
        }
        let out = std::slice::from_raw_parts_mut(out, cap);
        e.frame(monitor, now_ms, px_per_cm, cur, out, bounds)
    })
}

#[no_mangle]
pub extern "C" fn cb_copy_buf() -> usize {
    crate::COPY_BUF
}
