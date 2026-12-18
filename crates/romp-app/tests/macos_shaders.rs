#![cfg(target_os = "macos")]

use librashader::presets::ShaderFeatures;
use librashader::runtime::gl::FilterChain;
use std::ffi::{c_void, CString};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::Arc;

#[link(name = "OpenGL", kind = "framework")]
extern "C" {
    fn CGLChoosePixelFormat(attrs: *const i32, format: *mut *mut c_void, count: *mut i32) -> i32;
    fn CGLCreateContext(format: *mut c_void, share: *mut c_void, ctx: *mut *mut c_void) -> i32;
    fn CGLSetCurrentContext(ctx: *mut c_void) -> i32;
    fn CGLDestroyContext(ctx: *mut c_void) -> i32;
    fn CGLDestroyPixelFormat(format: *mut c_void) -> i32;
}

fn compile(dir: &Path, gl: &Arc<glow::Context>, failures: &mut Vec<String>) {
    for entry in dir.read_dir().unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            compile(&path, gl, failures);
        } else if path.extension().is_some_and(|ext| ext == "slangp") {
            eprintln!("Compiling {}", path.display());
            // SAFETY: the test keeps its GL context current throughout compilation.
            if let Err(e) = unsafe {
                FilterChain::load_from_path(&path, ShaderFeatures::NONE, gl.clone(), None)
            } {
                failures.push(format!("{}: {e}", path.display()));
            }
        }
    }
}

#[test]
#[ignore = "requires a Mac with an accelerated OpenGL context"]
fn bundled_presets_compile_on_macos() {
    // Core profile, accelerated, allow offline renderers.
    let attrs = [99, 0x3200, 73, 96, 0];
    let mut format = null_mut();
    let mut ctx = null_mut();
    let mut failures = Vec::new();
    // SAFETY: the terminated attributes and output pointers live through the calls.
    // GL objects are created and released on this thread before releasing CGL.
    unsafe {
        assert_eq!(CGLChoosePixelFormat(attrs.as_ptr(), &mut format, &mut 0), 0);
        assert_eq!(CGLCreateContext(format, null_mut(), &mut ctx), 0);
        CGLDestroyPixelFormat(format);
        assert_eq!(CGLSetCurrentContext(ctx), 0);
        let gl = glow::Context::from_loader_function(|name| {
            libc::dlsym(libc::RTLD_DEFAULT, CString::new(name).unwrap().as_ptr()).cast_const()
        });
        compile(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("shaders")
                .as_path(),
            &Arc::new(gl),
            &mut failures,
        );
        CGLSetCurrentContext(null_mut());
        CGLDestroyContext(ctx);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
