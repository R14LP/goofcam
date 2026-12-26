//! Direct3D 11 basics: device, textures, shaders and full-screen passes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context as _, Result};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

pub use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM as BGRA, DXGI_FORMAT_R16G16B16A16_FLOAT as HALF, DXGI_FORMAT_R8_UNORM as R8, DXGI_FORMAT_R8G8_UNORM as RG8, DXGI_FORMAT_R8G8B8A8_UNORM as RGBA};

macro_rules! shaders {
    ($($name:ident),*) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Ps { $($name),* }
        const PIXEL_SHADERS: &[(Ps, &[u8])] = &[$((Ps::$name, include_bytes!(concat!(env!("OUT_DIR"), "/ps_", stringify!($name), ".cso")))),*];
    };
}
shaders!(crop, shrink, copy, nv12_y, nv12_uv, texture, views, multiply, mask, color, warp, retouch, iris, blur, background, fill_start, fill_blur, fill, patch, swap, paint, ink, neon, glitch, mosh_flow, mosh_delta, mosh_apply, mosh_break, ui);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blend {
    Replace,
    Normal,
    Multiply,
    Add,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct UiVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// A 2D texture that can be drawn to, sampled, or both.
#[derive(Clone)]
pub struct Texture {
    pub raw: ID3D11Texture2D,
    pub srv: Option<ID3D11ShaderResourceView>,
    pub rtv: Option<ID3D11RenderTargetView>,
    pub width: u32,
    pub height: u32,
    pub format: DXGI_FORMAT,
}

pub struct Gpu {
    pub device: ID3D11Device,
    state: Mutex<State>,
}

/// The immediate context plus fixed pipeline objects. Holding the guard gives
/// one thread exclusive use of the context, so passes never interleave.
pub struct State {
    pub ctx: ID3D11DeviceContext,
    ps: HashMap<Ps, ID3D11PixelShader>,
    vs_full: ID3D11VertexShader,
    vs_mesh: ID3D11VertexShader,
    vs_ui: ID3D11VertexShader,
    mesh_layout: ID3D11InputLayout,
    ui_layout: ID3D11InputLayout,
    params: ID3D11Buffer,
    vertices: Buffer,
    indices: Buffer,
    blend: [ID3D11BlendState; 3],
    raster: ID3D11RasterizerState,
    raster_scissor: ID3D11RasterizerState,
    samplers: [Option<ID3D11SamplerState>; 2],
}

struct Buffer {
    raw: Option<ID3D11Buffer>,
    size: usize,
    bind: D3D11_BIND_FLAG,
}

fn bytes_of<T: Copy>(data: &[T]) -> &[u8] {
    // SAFETY: Plain-old-data slices viewed as bytes.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast(), std::mem::size_of_val(data)) }
}

/// Calls a D3D creation function with an `Option` out parameter.
fn made<T>(create: impl FnOnce(&mut Option<T>) -> windows::core::Result<()>) -> Result<T> {
    let mut out = None;
    create(&mut out)?;
    out.context("Direct3D returned nothing")
}

impl Gpu {
    pub fn new() -> Result<Arc<Self>> {
        let mut last = None;
        // WARP is Microsoft's software renderer: slow, but keeps odd machines working.
        for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            for flags in [D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_CREATE_DEVICE_BGRA_SUPPORT] {
                let (mut device, mut ctx) = (None, None);
                // SAFETY: Valid out pointers; default adapter.
                let result = unsafe {
                    D3D11CreateDevice(None, driver, HMODULE::default(), flags, Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))
                };
                match result {
                    Ok(()) => return Self::with_device(device.context("device")?, ctx.context("context")?),
                    Err(e) => last = Some(e),
                }
            }
        }
        Err(last.expect("tried at least one driver")).context("Direct3D 11 is not available")
    }

    fn with_device(device: ID3D11Device, ctx: ID3D11DeviceContext) -> Result<Arc<Self>> {
        // The camera decoder uses this device from its own threads.
        // SAFETY: Live interfaces.
        unsafe {
            let _ = ctx.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        }
        let vs = |code: &[u8]| made(|o| unsafe { device.CreateVertexShader(code, None, Some(o)) });
        let element = |name, format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            SemanticIndex: 0,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: offset,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        };
        let (pos, uv, color) = (
            element(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, 0),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 8),
            element(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, 16),
        );
        let mesh_code = include_bytes!(concat!(env!("OUT_DIR"), "/vs_mesh.cso"));
        let ui_code = include_bytes!(concat!(env!("OUT_DIR"), "/vs_ui.cso"));
        let blend = |src, dst| {
            let mut desc = D3D11_BLEND_DESC::default();
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: src,
                DestBlend: dst,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            // SAFETY: Valid description and out pointer.
            made(|o| unsafe { device.CreateBlendState(&desc, Some(o)) })
        };
        let sampler = |mode| {
            let desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: mode,
                AddressV: mode,
                AddressW: mode,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: D3D11_FLOAT32_MAX,
                ..Default::default()
            };
            // SAFETY: Valid description and out pointer.
            made(|o| unsafe { device.CreateSamplerState(&desc, Some(o)) })
        };
        let raster = |scissor: bool| {
            let desc = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ScissorEnable: scissor.into(), ..Default::default() };
            // SAFETY: Valid description and out pointer.
            made(|o| unsafe { device.CreateRasterizerState(&desc, Some(o)) })
        };
        let params_desc = D3D11_BUFFER_DESC {
            ByteWidth: PARAMS as u32 * 16,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        // SAFETY: Valid bytecode compiled at build time, valid descriptions.
        let state = unsafe {
            State {
                ps: PIXEL_SHADERS.iter().map(|(name, code)| Ok((*name, made(|o| device.CreatePixelShader(code, None, Some(o)))?))).collect::<Result<_>>()?,
                vs_full: vs(include_bytes!(concat!(env!("OUT_DIR"), "/vs_full.cso")))?,
                vs_mesh: vs(mesh_code)?,
                vs_ui: vs(ui_code)?,
                mesh_layout: made(|o| device.CreateInputLayout(&[pos, uv], mesh_code, Some(o)))?,
                ui_layout: made(|o| device.CreateInputLayout(&[pos, uv, color], ui_code, Some(o)))?,
                params: made(|o| device.CreateBuffer(&params_desc, None, Some(o)))?,
                vertices: Buffer { raw: None, size: 0, bind: D3D11_BIND_VERTEX_BUFFER },
                indices: Buffer { raw: None, size: 0, bind: D3D11_BIND_INDEX_BUFFER },
                blend: [blend(D3D11_BLEND_ONE, D3D11_BLEND_INV_SRC_ALPHA)?, blend(D3D11_BLEND_DEST_COLOR, D3D11_BLEND_ZERO)?, blend(D3D11_BLEND_ONE, D3D11_BLEND_ONE)?],
                raster: raster(false)?,
                raster_scissor: raster(true)?,
                samplers: [Some(sampler(D3D11_TEXTURE_ADDRESS_CLAMP)?), Some(sampler(D3D11_TEXTURE_ADDRESS_BORDER)?)],
                ctx,
            }
        };
        Ok(Arc::new(Self { device, state: Mutex::new(state) }))
    }

    /// True after a driver update or crash; everything on the GPU is gone then.
    pub fn lost(&self) -> bool {
        // SAFETY: Plain query on a live device.
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[allow(clippy::too_many_arguments)]
    fn texture(&self, width: u32, height: u32, format: DXGI_FORMAT, usage: D3D11_USAGE, bind: u32, cpu: u32, data: Option<(&[u8], u32)>) -> Result<Texture> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: usage,
            BindFlags: bind,
            CPUAccessFlags: cpu,
            MiscFlags: 0,
        };
        let init = data.map(|(bytes, pitch)| {
            assert!(bytes.len() >= (pitch * height) as usize, "texture data too short");
            D3D11_SUBRESOURCE_DATA { pSysMem: bytes.as_ptr().cast(), SysMemPitch: pitch, SysMemSlicePitch: 0 }
        });
        // SAFETY: Valid description; initial data covers the whole texture.
        unsafe {
            let raw = made(|o| self.device.CreateTexture2D(&desc, init.as_ref().map(std::ptr::from_ref), Some(o)))?;
            let srv = (bind & D3D11_BIND_SHADER_RESOURCE.0 as u32 != 0).then(|| made(|o| self.device.CreateShaderResourceView(&raw, None, Some(o)))).transpose()?;
            let rtv = (bind & D3D11_BIND_RENDER_TARGET.0 as u32 != 0).then(|| made(|o| self.device.CreateRenderTargetView(&raw, None, Some(o)))).transpose()?;
            Ok(Texture { raw, srv, rtv, width, height, format })
        }
    }

    /// A texture that passes can draw into and later sample.
    pub fn target(&self, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Texture> {
        self.texture(width, height, format, D3D11_USAGE_DEFAULT, (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32, 0, None)
    }

    /// A fixed RGBA image.
    pub fn image(&self, width: u32, height: u32, rgba: &[u8]) -> Result<Texture> {
        self.texture(width, height, RGBA, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE.0 as u32, 0, Some((rgba, width * 4)))
    }

    /// An empty sampled texture, filled later with `State::upload` or a copy.
    pub fn sampled(&self, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Texture> {
        self.texture(width, height, format, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE.0 as u32, 0, None)
    }

    /// CPU-readable copy destination.
    pub fn staging(&self, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Texture> {
        self.texture(width, height, format, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, None)
    }
}

pub const PARAMS: usize = 40;

impl State {
    fn write_buffer(&self, buffer: &ID3D11Buffer, bytes: &[u8]) -> Result<()> {
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Dynamic buffer at least `bytes.len()` long, unmapped right after the copy.
        unsafe {
            self.ctx.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), map.pData.cast::<u8>(), bytes.len());
            self.ctx.Unmap(buffer, 0);
        }
        Ok(())
    }

    fn fill(&self, buffer: &mut Buffer, bytes: &[u8]) -> Result<ID3D11Buffer> {
        if buffer.size < bytes.len() || buffer.raw.is_none() {
            buffer.size = bytes.len().next_power_of_two().max(4096);
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: buffer.size as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: buffer.bind.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            // SAFETY: Live device, valid description.
            buffer.raw = Some(unsafe { made(|o| self.ctx.GetDevice()?.CreateBuffer(&desc, None, Some(o)))? });
        }
        let raw = buffer.raw.clone().context("buffer")?;
        self.write_buffer(&raw, bytes)?;
        Ok(raw)
    }

    pub fn params(&self, values: &[[f32; 4]]) -> Result<()> {
        assert!(values.len() <= PARAMS);
        self.write_buffer(&self.params, bytes_of(values))
    }

    fn begin(&self, target: &ID3D11RenderTargetView, width: u32, height: u32, ps: Ps, inputs: &[&Texture], blend: Blend) {
        let views: Vec<_> = (0..3).map(|i| inputs.get(i).and_then(|t| t.srv.clone())).collect();
        let viewport = D3D11_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, ..Default::default() };
        // SAFETY: All bound objects belong to this device; every state a pass uses is set here.
        unsafe {
            // Unbind inputs first: one of them may be the new target.
            self.ctx.PSSetShaderResources(0, Some(&[None, None, None]));
            self.ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            self.ctx.PSSetShaderResources(0, Some(&views));
            self.ctx.RSSetViewports(Some(&[viewport]));
            self.ctx.RSSetState(&self.raster);
            let state = match blend {
                Blend::Replace => None,
                Blend::Normal => Some(&self.blend[0]),
                Blend::Multiply => Some(&self.blend[1]),
                Blend::Add => Some(&self.blend[2]),
            };
            self.ctx.OMSetBlendState(state, None, u32::MAX);
            self.ctx.PSSetShader(&self.ps[&ps], None);
            self.ctx.PSSetSamplers(0, Some(&self.samplers));
            let params = [Some(self.params.clone())];
            self.ctx.PSSetConstantBuffers(0, Some(&params));
            self.ctx.VSSetConstantBuffers(0, Some(&params));
            self.ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        }
    }

    /// Runs one full-screen pass from `inputs` into `target`.
    pub fn pass(&self, target: &Texture, ps: Ps, inputs: &[&Texture], params: &[[f32; 4]]) -> Result<()> {
        if !params.is_empty() {
            self.params(params)?;
        }
        self.begin(target.rtv.as_ref().context("not a render target")?, target.width, target.height, ps, inputs, Blend::Replace);
        // SAFETY: The vertex shader generates its own vertices.
        unsafe {
            self.ctx.IASetInputLayout(None);
            self.ctx.VSSetShader(&self.vs_full, None);
            self.ctx.Draw(3, 0);
        }
        Ok(())
    }

    /// Draws indexed triangles over `target`.
    #[allow(clippy::too_many_arguments)]
    pub fn mesh(&mut self, target: &Texture, ps: Ps, inputs: &[&Texture], params: &[[f32; 4]], blend: Blend, vertices: &[Vertex], indices: &[u32]) -> Result<()> {
        if indices.is_empty() {
            return Ok(());
        }
        self.params(params)?;
        self.geometry(bytes_of(vertices), bytes_of(indices), size_of::<Vertex>())?;
        self.begin(target.rtv.as_ref().context("not a render target")?, target.width, target.height, ps, inputs, blend);
        // SAFETY: Buffers were just filled for this layout.
        unsafe {
            self.ctx.IASetInputLayout(&self.mesh_layout);
            self.ctx.VSSetShader(&self.vs_mesh, None);
            self.ctx.DrawIndexed(indices.len() as u32, 0, 0);
        }
        Ok(())
    }

    fn geometry(&mut self, vertices: &[u8], indices: &[u8], stride: usize) -> Result<()> {
        let mut vb = std::mem::replace(&mut self.vertices, Buffer { raw: None, size: 0, bind: D3D11_BIND_VERTEX_BUFFER });
        let mut ib = std::mem::replace(&mut self.indices, Buffer { raw: None, size: 0, bind: D3D11_BIND_INDEX_BUFFER });
        let result = self.fill(&mut vb, vertices).and_then(|v| Ok((v, self.fill(&mut ib, indices)?)));
        (self.vertices, self.indices) = (vb, ib);
        let (v, i) = result?;
        // SAFETY: Live buffers; pointers are only read during the call.
        unsafe {
            self.ctx.IASetVertexBuffers(0, 1, Some(&Some(v)), Some(&(stride as u32)), Some(&0));
            self.ctx.IASetIndexBuffer(&i, DXGI_FORMAT_R32_UINT, 0);
        }
        Ok(())
    }

    /// Draws one user-interface batch, clipped to `clip` (left, top, right, bottom pixels).
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, target: &ID3D11RenderTargetView, size: (u32, u32), scale: f32, texture: &Texture, clip: [i32; 4], vertices: &[UiVertex], indices: &[u32]) -> Result<()> {
        if indices.is_empty() {
            return Ok(());
        }
        self.params(&[[2.0 * scale / size.0 as f32, 2.0 * scale / size.1 as f32, 0.0, 0.0]])?;
        self.geometry(bytes_of(vertices), bytes_of(indices), size_of::<UiVertex>())?;
        self.begin(target, size.0, size.1, Ps::ui, &[texture], Blend::Normal);
        // SAFETY: Buffers were just filled for this layout.
        unsafe {
            self.ctx.RSSetState(&self.raster_scissor);
            self.ctx.RSSetScissorRects(Some(&[windows::Win32::Foundation::RECT { left: clip[0], top: clip[1], right: clip[2], bottom: clip[3] }]));
            self.ctx.IASetInputLayout(&self.ui_layout);
            self.ctx.VSSetShader(&self.vs_ui, None);
            self.ctx.DrawIndexed(indices.len() as u32, 0, 0);
        }
        Ok(())
    }

    pub fn clear(&self, target: &ID3D11RenderTargetView, color: [f32; 4]) {
        // SAFETY: Live render target of this device.
        unsafe { self.ctx.ClearRenderTargetView(target, &color) }
    }

    pub fn copy(&self, dst: &Texture, src: &Texture) {
        // SAFETY: Same-size, same-format textures of this device.
        unsafe { self.ctx.CopyResource(&dst.raw, &src.raw) }
    }

    /// Replaces a rectangle of a sampled texture. `pitch` is bytes per row.
    pub fn upload(&self, dst: &Texture, rect: Option<[u32; 4]>, bytes: &[u8], pitch: u32) {
        let area = rect.map(|[left, top, right, bottom]| D3D11_BOX { left, top, front: 0, right, bottom, back: 1 });
        let rows = rect.map_or(dst.height, |r| r[3] - r[1]);
        assert!(bytes.len() >= (pitch * rows) as usize, "upload too short");
        // SAFETY: The source covers every row of the destination area.
        unsafe { self.ctx.UpdateSubresource(&dst.raw, 0, area.as_ref().map(std::ptr::from_ref), bytes.as_ptr().cast(), pitch, 0) }
    }

    /// Copies `src` to `staging` and hands its rows (without padding) to `row`.
    pub fn read(&self, staging: &Texture, src: &Texture, bytes_per_pixel: usize, mut row: impl FnMut(usize, &[u8])) -> Result<()> {
        self.copy(staging, src);
        self.map_rows(staging, bytes_per_pixel, &mut row)
    }

    pub fn map_rows(&self, staging: &Texture, bytes_per_pixel: usize, row: &mut dyn FnMut(usize, &[u8])) -> Result<()> {
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Staging texture mapped for reading; rows stay inside the mapping.
        unsafe {
            self.ctx.Map(&staging.raw, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for y in 0..staging.height as usize {
                row(y, std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize), staging.width as usize * bytes_per_pixel));
            }
            self.ctx.Unmap(&staging.raw, 0);
        }
        Ok(())
    }
}
