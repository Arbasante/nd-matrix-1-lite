//! Linux: the pixel format of the window, asked for before the window is made.
//!
//! NOTE (nd matrix 1): baseview panics when the graphics driver does not have the exact format it is
//! told to use, and on X11 that panic ends the host. egui needs no sRGB, alpha, depth or stencil of
//! the window, so the first of a few formats the driver has is as good as the one of upstream.

use baseview::gl::GlConfig;
use std::ffi::c_int;
use x11::{glx, xlib};

/// `GLX_FRAMEBUFFER_SRGB_CAPABLE_ARB` of `GL/glxext.h`, the value baseview passes.
const SRGB_CAPABLE: c_int = 0x20B2;

/// `wish`, or the closest format the driver has; `None` without any (or without a display).
pub fn available(wish: GlConfig) -> Option<GlConfig> {
    // SAFETY: the display is our own connection, opened and closed here and checked for null.
    unsafe {
        let display = xlib::XOpenDisplay(std::ptr::null());
        if display.is_null() {
            return None;
        }
        let found = candidates(wish).into_iter().find(|c| has(display, c));
        xlib::XCloseDisplay(display);
        found
    }
}

/// From what upstream asks for to the plainest window.
fn candidates(wish: GlConfig) -> [GlConfig; 4] {
    let other = GlConfig { srgb: !wish.srgb, ..wish.clone() };
    let plain = |config: &GlConfig| GlConfig { alpha_bits: 0, depth_bits: 0, stencil_bits: 0, ..config.clone() };
    let (plain_wish, plain_other) = (plain(&wish), plain(&other));
    [wish, other, plain_wish, plain_other]
}

/// The question baseview asks when it makes the window.
unsafe fn has(display: *mut xlib::Display, config: &GlConfig) -> bool {
    #[rustfmt::skip]
    let wanted = [
        glx::GLX_X_RENDERABLE, 1,
        glx::GLX_X_VISUAL_TYPE, glx::GLX_TRUE_COLOR,
        glx::GLX_DRAWABLE_TYPE, glx::GLX_WINDOW_BIT,
        glx::GLX_RENDER_TYPE, glx::GLX_RGBA_BIT,
        glx::GLX_RED_SIZE, config.red_bits as c_int,
        glx::GLX_GREEN_SIZE, config.green_bits as c_int,
        glx::GLX_BLUE_SIZE, config.blue_bits as c_int,
        glx::GLX_ALPHA_SIZE, config.alpha_bits as c_int,
        glx::GLX_DEPTH_SIZE, config.depth_bits as c_int,
        glx::GLX_STENCIL_SIZE, config.stencil_bits as c_int,
        glx::GLX_DOUBLEBUFFER, config.double_buffer as c_int,
        glx::GLX_SAMPLE_BUFFERS, config.samples.is_some() as c_int,
        glx::GLX_SAMPLES, config.samples.unwrap_or(0) as c_int,
        SRGB_CAPABLE, config.srgb as c_int,
        0,
    ];
    let mut count = 0;
    let screen = xlib::XDefaultScreen(display);
    let list = glx::glXChooseFBConfig(display, screen, wanted.as_ptr(), &mut count);
    if list.is_null() {
        return false;
    }
    let visual = if count > 0 { glx::glXGetVisualFromFBConfig(display, *list) } else { std::ptr::null_mut() };
    xlib::XFree(list.cast());
    if visual.is_null() {
        return false;
    }
    xlib::XFree(visual.cast());
    true
}
