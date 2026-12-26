//! Camera input through Media Foundation, decoded straight into GPU textures. Network cameras are in `network`, virtual ones of the old kind in `directshow`.

use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE};
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::{GUID, Interface, PCWSTR, PWSTR, w};

use crate::directshow;
use crate::gpu::{BGRA, Gpu, Texture};
use crate::network::{self, Stream};
use crate::transform::Picture;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraInfo {
    pub name: String,
    /// Stable device path or network address, used to remember the user's choice.
    pub link: String,
}

/// Initialises COM and Media Foundation for a worker thread.
pub fn init_thread() -> Result<()> {
    init(COINIT_MULTITHREADED)
}

/// The same for the window thread, where drag and drop needs a single-threaded apartment.
pub fn init_window_thread() -> Result<()> {
    init(COINIT_APARTMENTTHREADED)
}

fn init(model: COINIT) -> Result<()> {
    // SAFETY: Standard per-thread initialisation; S_FALSE (already done) is fine.
    unsafe {
        let _ = CoInitializeEx(None, model);
        MFStartup(MF_VERSION, MFSTARTUP_LITE).context("Media Foundation is not available")?;
    }
    Ok(())
}

fn text(activate: &IMFActivate, key: &GUID) -> Option<String> {
    let (mut value, mut len) = (PWSTR::null(), 0);
    // SAFETY: The returned string is copied, then freed as documented.
    unsafe {
        activate.GetAllocatedString(key, &mut value, &mut len).ok()?;
        let text = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

fn devices() -> Result<Vec<(CameraInfo, IMFActivate)>> {
    let mut attributes = None;
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: The array and its interfaces are owned by us after the call.
    unsafe {
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes: IMFAttributes = attributes.context("attributes")?;
        attributes.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        MFEnumDeviceSources(&attributes, &mut list, &mut count)?;
        let mut found = Vec::new();
        for i in 0..count as usize {
            let Some(device) = (*list.add(i)).take() else { continue };
            let name = text(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME).unwrap_or_default();
            let link = text(&device, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK).unwrap_or_default();
            found.push((CameraInfo { name, link }, device));
        }
        CoTaskMemFree(Some(list.cast()));
        Ok(found)
    }
}

/// Every camera except our own virtual one, which would feed back into itself.
pub fn cameras() -> Vec<CameraInfo> {
    let modern = devices().unwrap_or_default().into_iter().map(|(info, _)| info).filter(|c| !c.name.starts_with(crate::APP_NAME));
    modern.chain(directshow::cameras()).collect()
}

/// The same, followed by the user's network cameras.
pub fn all_cameras(network: &[String]) -> Vec<CameraInfo> {
    let network = network.iter().map(|link| CameraInfo { name: format!("RTSP · {}", network::name(link)), link: link.clone() });
    cameras().into_iter().chain(network).collect()
}

/// Set by the effect editor while it wants the webcam. The program then leaves the camera to it,
/// unless another program is watching.
const LENT: PCWSTR = w!("Local\\GoofcamEditorCamera");

/// Asks the program to leave the camera alone, for as long as this lives.
pub struct Loan(HANDLE);

// SAFETY: A kernel handle may be closed from any thread.
unsafe impl Send for Loan {}

impl Loan {
    pub fn new() -> Result<Self> {
        // SAFETY: Named mutex that is only used as a sign, never waited on.
        Ok(Self(unsafe { CreateMutexW(None, false, LENT)? }))
    }
}

impl Drop for Loan {
    fn drop(&mut self) {
        // SAFETY: Our own handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Whether the effect editor has the camera right now.
pub fn lent() -> bool {
    // SAFETY: Opens the name if it exists and closes it again.
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, LENT).is_ok_and(|h| CloseHandle(h).is_ok()) }
}

/// Missing in the `windows` crate: joins a camera that another program controls, in the format that one chose.
const SHARE_MODE: GUID = GUID::from_u128(0x44d1a9bc_2999_4238_ae43_0730ceb2ab1b);

pub struct Camera {
    input: Input,
    gpu: Arc<Gpu>,
    frame: Option<Texture>,
}

enum Input {
    Device(Device),
    Network(Stream),
    DirectShow(directshow::Camera),
}

struct Device {
    source: IMFMediaSource,
    reader: IMFSourceReader,
    width: u32,
    height: u32,
}

/// Prefers 720p at 30 fps; more pixels or frames only cost power here.
pub(crate) fn score(width: u32, height: u32, fps: f32) -> i64 {
    let mut s = -(i64::from(height) - 720).abs();
    if height < 720 {
        s -= 200;
    }
    if width * 9 != height * 16 {
        s -= 150;
    }
    s - if fps < 29.0 { ((30.0 - fps) * 60.0) as i64 } else { ((fps - 30.0) * 2.0) as i64 }
}

impl Camera {
    /// `shared` joins a camera that somebody else is using; on a free camera it gives whatever format is set.
    /// Network cameras do not need it, and connect only after this returned.
    pub fn open(gpu: &Arc<Gpu>, link: &str, shared: bool) -> Result<Self> {
        let input = if network::is_network(link) {
            Input::Network(Stream::open(link)?)
        } else if directshow::is_directshow(link) {
            Input::DirectShow(directshow::Camera::open(link)?)
        } else {
            Input::Device(Device::open(gpu, link, shared)?)
        };
        Ok(Self { input, gpu: gpu.clone(), frame: None })
    }

    /// Waits for the next frame. `None` means nothing arrived this time.
    pub fn next_frame(&mut self) -> Result<Option<Texture>> {
        let picture = match &mut self.input {
            Input::Device(device) => device.next()?.map(|s| Picture::Sample(s, device.width, device.height)),
            Input::Network(stream) => stream.next(&self.gpu)?,
            Input::DirectShow(camera) => camera.next_picture()?,
        };
        match picture {
            Some(Picture::Sample(sample, width, height)) => self.texture(&sample, width, height).map(Some),
            Some(Picture::Pixels(pixels, width, height)) => {
                let frame = self.frame(width, height, BGRA)?;
                self.gpu.lock().upload(&frame, None, &pixels, width * 4);
                Ok(Some(frame))
            }
            None => Ok(None),
        }
    }

    /// `width` and `height` are only needed for pictures in ordinary memory.
    fn texture(&mut self, sample: &IMFSample, width: u32, height: u32) -> Result<Texture> {
        // SAFETY: The buffer stays alive through `sample` until the copy is recorded.
        unsafe {
            let buffer = sample.GetBufferByIndex(0)?;
            if let Ok(dxgi) = buffer.cast::<IMFDXGIBuffer>() {
                let mut raw = std::ptr::null_mut();
                dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                if raw.is_null() {
                    return Err(windows::core::Error::from(E_FAIL).into());
                }
                let texture = ID3D11Texture2D::from_raw(raw);
                let slice = dxgi.GetSubresourceIndex()?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut desc);
                let frame = self.frame(desc.Width, desc.Height, desc.Format)?;
                self.gpu.lock().ctx.CopySubresourceRegion(&frame.raw, 0, 0, 0, 0, &texture, slice, None);
                return Ok(frame);
            }
            // Software path: rows from the locked buffer.
            let frame = self.frame(width, height, BGRA)?;
            let flat = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut len) = (std::ptr::null_mut(), 0);
            flat.Lock(&mut data, None, Some(&mut len))?;
            let bytes = std::slice::from_raw_parts(data, len as usize);
            if len >= width * height * 4 {
                self.gpu.lock().upload(&frame, None, bytes, width * 4);
            }
            flat.Unlock()?;
            Ok(frame)
        }
    }

    fn frame(&mut self, width: u32, height: u32, format: crate::gpu::DXGI_FORMAT) -> Result<Texture> {
        if self.frame.as_ref().is_none_or(|f| (f.width, f.height, f.format) != (width, height, format)) {
            self.frame = Some(self.gpu.sampled(width, height, format)?);
        }
        self.frame.clone().context("frame")
    }
}

impl Device {
    fn open(gpu: &Gpu, link: &str, shared: bool) -> Result<Self> {
        let (_, activate) = devices()?.into_iter().find(|(c, _)| c.link == link).context("camera is not connected")?;
        let (mut token, mut manager, mut attributes) = (0, None, None);
        // SAFETY: Standard source-reader setup with live interfaces.
        unsafe {
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager: IMFDXGIDeviceManager = manager.context("device manager")?;
            manager.ResetDevice(&gpu.device, token)?;
            MFCreateAttributes(&mut attributes, 4)?;
            let attributes: IMFAttributes = attributes.context("attributes")?;
            attributes.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
            attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            attributes.SetUINT32(&MF_LOW_LATENCY, 1)?;
            if shared {
                activate.SetUINT32(&SHARE_MODE, 1)?;
            }
            let source: IMFMediaSource = activate.ActivateObject()?;
            let result = Self::configure(&source, &attributes, shared);
            if result.is_err() {
                let _ = source.Shutdown();
            }
            result
        }
    }

    unsafe fn configure(source: &IMFMediaSource, attributes: &IMFAttributes, shared: bool) -> Result<Self> {
        // SAFETY: Called with live interfaces from `open`.
        unsafe {
            let reader = MFCreateSourceReaderFromMediaSource(source, attributes)?;
            let mut best: Option<(i64, IMFMediaType, u32, u32)> = None;
            for i in 0.. {
                // The format of a shared camera is not ours to choose.
                let kind = if shared && i == 0 { reader.GetCurrentMediaType(VIDEO) } else if shared { break } else { reader.GetNativeMediaType(VIDEO, i) };
                let Ok(kind) = kind else { break };
                let (Ok(size), Ok(rate)) = (kind.GetUINT64(&MF_MT_FRAME_SIZE), kind.GetUINT64(&MF_MT_FRAME_RATE)) else { continue };
                let (w, h) = ((size >> 32) as u32, size as u32);
                let fps = (rate >> 32) as f32 / (rate as u32).max(1) as f32;
                let s = score(w, h, fps);
                if best.as_ref().is_none_or(|b| s > b.0) {
                    best = Some((s, kind, w, h));
                }
            }
            let (_, native, width, height) = best.context("the camera offers no video format")?;
            if !shared {
                reader.cast::<IMFSourceReaderEx>()?.SetNativeMediaType(VIDEO, &native)?;
            }
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_ARGB32)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(width) << 32 | u64::from(height))?;
            reader.SetCurrentMediaType(VIDEO, None, &output).context("cannot convert this camera's format")?;
            Ok(Self { source: source.clone(), reader, width, height })
        }
    }

    fn next(&self) -> Result<Option<IMFSample>> {
        let (mut flags, mut sample) = (0, None);
        // SAFETY: Synchronous read into valid outputs.
        unsafe { self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))? };
        if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
            bail!("the camera stopped");
        }
        Ok(sample)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // Turns the camera light off right away.
        // SAFETY: Live source, shut down once.
        let _ = unsafe { self.source.Shutdown() };
    }
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn picks_a_sensible_mode() {
        let modes = [(640, 480, 30.0), (1280, 720, 10.0), (1280, 720, 30.0), (1920, 1080, 30.0), (1280, 720, 60.0), (3840, 2160, 30.0)];
        let best = modes.iter().max_by_key(|m| score(m.0, m.1, m.2)).expect("mode");
        assert_eq!(*best, (1280, 720, 30.0));
        // A smooth small picture beats a 10 fps slide show.
        assert!(score(640, 480, 30.0) > score(1280, 720, 10.0));
    }
}
