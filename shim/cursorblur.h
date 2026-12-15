// C ABI of the Rust engine (core/src/ffi.rs). Keep the structs in step with core/src/lib.rs.
#pragma once

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct CbEngine CbEngine;

typedef struct {
    bool    enabled;
    int32_t opacity;      // 1-100 %
    int32_t min_speed_cm; // 0-100 cm/s on the main monitor (0: any speed)
    int32_t trail_ms;     // 10-150
} CbSettings;

typedef struct {
    double x, y; // top-left, monitor-local logical px
    float  a;    // 0-1
} CbCopy;

typedef struct {
    double x, y, w, h;
} CbRect;

typedef struct {
    double hotspot_x, hotspot_y; // logical px
    double w, h;                 // logical px
} CbCursor;

CbEngine* cb_engine_new(void);
void      cb_engine_free(CbEngine* e);
void      cb_set_settings(CbEngine* e, CbSettings s);
bool      cb_toggle(CbEngine* e);
bool      cb_enabled(CbEngine* e);
void      cb_clear(CbEngine* e);
bool      cb_on_move(CbEngine* e, int64_t monitor, double x, double y, double now_ms, double mon_w, double mon_h, double px_per_cm);
bool      cb_trail_bounds(CbEngine* e, const CbCursor* cur, CbRect* out);
size_t    cb_frame(CbEngine* e, int64_t monitor, double now_ms, double px_per_cm, const CbCursor* cur, CbCopy* out, size_t cap, CbRect* bounds);
size_t    cb_copy_buf(void);

#ifdef __cplusplus
}
#endif
