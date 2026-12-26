//! Compiles the shaders at build time, so mistakes show up here and startup stays fast.

use std::{env, fs, path::Path};

use windows::Win32::Graphics::Direct3D::{Fxc::*, ID3DBlob};
use windows::core::{PCSTR, s};

const SHADERS: &[&str] = &[
    "vs_full", "vs_mesh", "vs_ui", "ps_crop", "ps_shrink", "ps_copy", "ps_nv12_y", "ps_nv12_uv", "ps_texture", "ps_views", "ps_multiply", "ps_mask", "ps_color", "ps_warp", "ps_retouch", "ps_iris", "ps_blur", "ps_background", "ps_fill_start", "ps_fill_blur", "ps_fill", "ps_patch", "ps_swap", "ps_paint", "ps_ink", "ps_neon", "ps_glitch", "ps_mosh_flow", "ps_mosh_delta", "ps_mosh_apply", "ps_mosh_break", "ps_ui",
];

fn main() {
    println!("cargo:rerun-if-changed=shaders/effects.hlsl");
    println!("cargo:rerun-if-changed=build.rs");
    // Where to find the built-in effects while developing. The installer's build must not contain a path of this computer.
    println!("cargo:rerun-if-env-changed=GOOFCAM_PACKAGE");
    let source = if env::var_os("GOOFCAM_PACKAGE").is_some() { String::new() } else { env::var("CARGO_MANIFEST_DIR").expect("folder") };
    println!("cargo:rustc-env=GOOFCAM_SOURCE={source}");
    let source = fs::read("shaders/effects.hlsl").expect("shader source");
    let out = env::var("OUT_DIR").expect("OUT_DIR");
    for name in SHADERS {
        let entry = format!("{name}\0");
        let target = if name.starts_with("vs") { s!("vs_5_0") } else { s!("ps_5_0") };
        let (mut code, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
        // SAFETY: Valid source slice, NUL-terminated names, writable outputs.
        let result = unsafe {
            D3DCompile(source.as_ptr().cast(), source.len(), s!("effects.hlsl"), None, None, PCSTR(entry.as_ptr()), target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut errors))
        };
        // SAFETY: Blob memory lives as long as the blob.
        let bytes = |b: &ID3DBlob| unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec() };
        if result.is_err() {
            panic!("{name}: {}", errors.map(|e| String::from_utf8_lossy(&bytes(&e)).into_owned()).unwrap_or_default());
        }
        fs::write(Path::new(&out).join(format!("{name}.cso")), bytes(&code.expect("bytecode"))).expect("write shader");
    }
}
