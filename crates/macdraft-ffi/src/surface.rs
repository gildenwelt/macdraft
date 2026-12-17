//! Turns the layer of a window into something wgpu can draw into.

use macdraft_render::Gpu;

/// `layer` must be the address of a `CAMetalLayer` that exists during the call. The surface keeps
/// its own reference to it.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn for_layer(gpu: &Gpu, layer: u64) -> Result<wgpu::Surface<'static>, String> {
    if layer == 0 {
        return Err("there is no layer".into());
    }
    let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer as usize as *mut _);
    // SAFETY: the app passes the address of the layer of a view that it holds during the call.
    let surface = unsafe { gpu.instance().create_surface_unsafe(target) };
    surface.map_err(|e| e.to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn for_layer(_: &Gpu, _: u64) -> Result<wgpu::Surface<'static>, String> {
    Err("windows are only supported on macOS".into())
}
