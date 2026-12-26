//! Draws egui output with Direct3D 11.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use egui::{ClippedPrimitive, TextureId, TexturesDelta, epaint::{ImageData, Primitive}};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

use crate::gpu::{BGRA, Gpu, RGBA, Texture, UiVertex};

/// The live camera picture inside egui.
pub const PREVIEW: TextureId = TextureId::User(0);
/// Its soft copy for the background.
pub const SOFT: TextureId = TextureId::User(1);

pub struct Painter {
    gpu: Arc<Gpu>,
    /// `None` draws into a plain texture, for tests.
    swapchain: Option<IDXGISwapChain1>,
    view: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
    textures: HashMap<TextureId, Texture>,
    // Reuse the conversion buffer across gallery meshes and frames.
    vertices: Vec<UiVertex>,
}

impl Painter {
    pub fn new(gpu: &Arc<Gpu>, window: HWND, size: (u32, u32), preview: &Texture, soft: &Texture) -> Result<Self> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: BGRA,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        // SAFETY: Live window and device.
        let swapchain = unsafe {
            let factory: IDXGIFactory2 = gpu.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            factory.CreateSwapChainForHwnd(&gpu.device, window, &desc, None, None).context("cannot draw into the window")?
        };
        Ok(Self { gpu: gpu.clone(), swapchain: Some(swapchain), view: None, size, vertices: Vec::new(), textures: HashMap::from([(PREVIEW, preview.clone()), (SOFT, soft.clone())]) })
    }

    /// Draws into `target` instead of a window.
    pub fn offscreen(gpu: &Arc<Gpu>, target: &Texture, preview: &Texture, soft: &Texture) -> Self {
        Self { gpu: gpu.clone(), swapchain: None, view: target.rtv.clone(), size: (target.width, target.height), vertices: Vec::new(), textures: HashMap::from([(PREVIEW, preview.clone()), (SOFT, soft.clone())]) }
    }

    pub fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if let Some(swapchain) = &self.swapchain
            && size != self.size
            && size.0 > 0
            && size.1 > 0
        {
            self.view = None;
            let state = self.gpu.lock();
            // SAFETY: No view of the old buffers is left, neither ours nor bound.
            unsafe {
                state.ctx.OMSetRenderTargets(None, None);
                state.ctx.Flush();
                swapchain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
            self.size = size;
        }
        Ok(())
    }

    fn update_textures(&mut self, delta: &TexturesDelta) -> Result<()> {
        for (id, change) in delta.set.iter().flat_map(|(id, changes)| changes.iter().map(move |c| (id, c))) {
            let ImageData::Color(image) = &change.image;
            let [w, h] = image.resolution().map(|s| s as u32);
            // SAFETY: Color32 is four plain bytes, RGBA.
            let bytes = unsafe { std::slice::from_raw_parts(image.pixels().as_ptr().cast::<u8>(), image.pixels().len() * 4) };
            match change.pos {
                Some([x, y]) => {
                    if let Some(texture) = self.textures.get(id) {
                        let (x, y) = (x as u32, y as u32);
                        self.gpu.lock().upload(texture, Some([x, y, x + w, y + h]), bytes, w * 4);
                    }
                }
                None => {
                    let texture = self.gpu.sampled(w, h, RGBA)?;
                    self.gpu.lock().upload(&texture, None, bytes, w * 4);
                    self.textures.insert(*id, texture);
                }
            }
        }
        Ok(())
    }

    pub fn paint(&mut self, scale: f32, primitives: &[ClippedPrimitive], delta: &TexturesDelta) -> Result<()> {
        self.update_textures(delta)?;
        if self.view.is_none()
            && let Some(swapchain) = &self.swapchain
        {
            // SAFETY: Buffer 0 of a live swap chain on this device.
            unsafe {
                let buffer: ID3D11Texture2D = swapchain.GetBuffer(0)?;
                self.gpu.device.CreateRenderTargetView(&buffer, None, Some(&mut self.view))?;
            }
        }
        let view = self.view.clone().context("window buffer")?;
        let mut state = self.gpu.lock();
        state.clear(&view, [0.07, 0.07, 0.09, 1.0]);
        for ClippedPrimitive { clip_rect, primitive } in primitives {
            let Primitive::Mesh(mesh) = primitive else { continue };
            let Some(texture) = self.textures.get(&mesh.texture_id) else { continue };
            let edge = |v: f32, max: u32| ((v * scale).round() as i32).clamp(0, max as i32);
            let clip = [edge(clip_rect.min.x, self.size.0), edge(clip_rect.min.y, self.size.1), edge(clip_rect.max.x, self.size.0), edge(clip_rect.max.y, self.size.1)];
            if clip[0] >= clip[2] || clip[1] >= clip[3] {
                continue;
            }
            self.vertices.clear();
            self.vertices.extend(mesh.vertices.iter().map(|v| UiVertex { pos: [v.pos.x, v.pos.y], uv: [v.uv.x, v.uv.y], color: v.color.to_array() }));
            state.ui(&view, self.size, scale, texture, clip, &self.vertices, &mesh.indices)?;
        }
        if let Some(swapchain) = &self.swapchain {
            // SAFETY: Live swap chain; presenting uses the context we hold.
            unsafe { swapchain.Present(0, DXGI_PRESENT(0)).ok()? };
        }
        drop(state);
        for id in &delta.free {
            self.textures.remove(id);
        }
        Ok(())
    }
}
