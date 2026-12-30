use super::*;

macro_rules! gl_fn {
    ($ctx:expr, $name:ident, $ty:ty) => {{
        let ptr = $ctx.get_proc_address(stringify!($name));
        assert!(!ptr.is_null(), "missing {}", stringify!($name));
        // SAFETY: Each call below supplies the corresponding OpenGL signature.
        unsafe { std::mem::transmute::<*const c_void, $ty>(ptr) }
    }};
}

#[test]
#[ignore = "requires Mesa with EGL_PLATFORM=surfaceless and LIBGL_ALWAYS_SOFTWARE=1"]
fn legacy_and_core_profiles() {
    // Both contexts use the default display. Terminate it before reopening it.
    {
        let ctx = HwGlContext::create(1, 1).unwrap();
        assert!(!ctx.request_context(RETRO_HW_CONTEXT_OPENGL_CORE, 99, 0));
        assert_eq!(ctx.get_current_framebuffer(), 0);
        assert!(ctx.request_context(RETRO_HW_CONTEXT_OPENGL, 0, 0));
        let fbo = ctx.get_current_framebuffer();
        assert_ne!(fbo, 0);

        let attrib = gl_fn!(
            ctx,
            glVertexAttribPointer,
            unsafe extern "C" fn(u32, i32, u32, u8, i32, *const c_void)
        );
        let disable = gl_fn!(ctx, glDisable, unsafe extern "C" fn(u32));
        let error = gl_fn!(ctx, glGetError, unsafe extern "C" fn() -> u32);
        let color = gl_fn!(ctx, glColor3f, unsafe extern "C" fn(f32, f32, f32));
        let rect = gl_fn!(ctx, glRectf, unsafe extern "C" fn(f32, f32, f32, f32));
        unsafe {
            // ScummVM uses the default vertex array and disables GL_INDEX_LOGIC_OP.
            // Both calls fail in a core profile.
            attrib(0, 2, 0x1406, 0, 0, std::ptr::null());
            disable(0x0BF1);
            assert_eq!(error(), 0);
            color(1.0, 0.0, 0.0);
            rect(-1.0, -1.0, 1.0, 1.0);
            assert_eq!(error(), 0);
        }

        assert!(ctx.request_context(RETRO_HW_CONTEXT_OPENGL, 0, 0));
        assert!(!ctx.request_context(RETRO_HW_CONTEXT_OPENGL_CORE, 3, 3));
        assert_eq!(ctx.get_current_framebuffer(), fbo);
        // Linux reads back the previous frame.
        ctx.readback_bgra(1, 1);
        assert_eq!(ctx.readback_bgra(1, 1), [0, 0, 255, 255]);
    }

    let ctx = HwGlContext::create(1, 1).unwrap();
    assert!(ctx.request_context(RETRO_HW_CONTEXT_OPENGL_CORE, 3, 3));
    let get = gl_fn!(ctx, glGetIntegerv, unsafe extern "C" fn(u32, *mut i32));
    let mut mask = 0;
    unsafe { get(0x9126, &mut mask) }; // GL_CONTEXT_PROFILE_MASK
    assert_eq!(mask, 1); // GL_CONTEXT_CORE_PROFILE_BIT
}
