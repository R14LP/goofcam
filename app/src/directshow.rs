//! Virtual cameras of the old kind, such as the one of OBS. They are plugins (DirectShow filters) that only
//! programs with this older interface can see; Media Foundation does not list them.
#![allow(non_snake_case, reason = "names of the Windows interfaces")]

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, CreateBindCtx, IMoniker};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, implement, interface, w};

use crate::capture::{CameraInfo, score};
use crate::transform::{self, Converter, Picture};

/// Names of cameras that are software. Real ones have another prefix and are also in Media Foundation's list.
const SOFTWARE: &str = "@device:sw:";
const SAMPLE_GRABBER: GUID = GUID::from_u128(0xc1f400a0_3f08_11d3_9f0b_006008039e37);
const NULL_RENDERER: GUID = GUID::from_u128(0xc1f400a4_3f08_11d3_9f0b_006008039e37);
/// How long a camera may be silent.
const PATIENCE: Duration = Duration::from_secs(10);

// Part of Windows, but missing in the `windows` crate.
#[interface("6B652FFF-11FE-4FCE-92AD-0266B5D7C78F")]
unsafe trait ISampleGrabber: IUnknown {
    unsafe fn SetOneShot(&self, one: BOOL) -> HRESULT;
    unsafe fn SetMediaType(&self, kind: *const AM_MEDIA_TYPE) -> HRESULT;
    unsafe fn GetConnectedMediaType(&self, kind: *mut AM_MEDIA_TYPE) -> HRESULT;
    unsafe fn SetBufferSamples(&self, keep: BOOL) -> HRESULT;
    unsafe fn GetCurrentBuffer(&self, size: *mut i32, buffer: *mut i32) -> HRESULT;
    unsafe fn GetCurrentSample(&self, sample: *mut *mut core::ffi::c_void) -> HRESULT;
    unsafe fn SetCallback(&self, callback: *mut core::ffi::c_void, method: i32) -> HRESULT;
}

#[interface("0579154A-2B53-4994-B0D0-E773148EFF85")]
unsafe trait ISampleGrabberCB: IUnknown {
    unsafe fn SampleCB(&self, time: f64, sample: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn BufferCB(&self, time: f64, data: *const u8, length: i32) -> HRESULT;
}

/// The newest picture that nobody took yet.
#[derive(Default)]
struct Mail {
    data: Mutex<Option<Vec<u8>>>,
    arrived: Condvar,
}

#[implement(ISampleGrabberCB)]
struct Receiver(Arc<Mail>);

impl ISampleGrabberCB_Impl for Receiver_Impl {
    unsafe fn SampleCB(&self, _: f64, _: *mut core::ffi::c_void) -> HRESULT {
        HRESULT(0)
    }

    unsafe fn BufferCB(&self, _: f64, data: *const u8, length: i32) -> HRESULT {
        if !data.is_null() && length > 0 {
            // SAFETY: The caller guarantees `length` bytes for the time of this call.
            let bytes = unsafe { std::slice::from_raw_parts(data, length as usize) };
            let mut slot = self.0.data.lock().unwrap_or_else(PoisonError::into_inner);
            let room = slot.get_or_insert_default();
            room.clear();
            room.extend_from_slice(bytes);
            self.0.arrived.notify_one();
        }
        HRESULT(0)
    }
}

/// A media type whose parts belong to us.
struct Kind(*mut AM_MEDIA_TYPE);

impl Kind {
    fn media_foundation(&self) -> Result<IMFMediaType> {
        // SAFETY: Live, complete media type.
        unsafe {
            let kind = MFCreateMediaType()?;
            MFInitMediaTypeFromAMMediaType(&kind, self.0)?;
            Ok(kind)
        }
    }
}

/// Frees what a media type points to, but not the structure itself.
unsafe fn clear(kind: &mut AM_MEDIA_TYPE) {
    // SAFETY: The caller owns both parts and does not use them again.
    unsafe {
        CoTaskMemFree(Some(kind.pbFormat.cast()));
        drop(std::mem::ManuallyDrop::take(&mut kind.pUnk));
    }
}

impl Drop for Kind {
    fn drop(&mut self) {
        // SAFETY: Allocated by the filter for us and freed once.
        unsafe {
            clear(&mut *self.0);
            CoTaskMemFree(Some(self.0.cast()));
        }
    }
}

pub fn is_directshow(link: &str) -> bool {
    link.starts_with(SOFTWARE)
}

fn devices() -> Result<Vec<(CameraInfo, IMoniker)>> {
    let mut found = Vec::new();
    // SAFETY: Standard enumeration; strings are copied, then freed as documented.
    unsafe {
        let list: ICreateDevEnum = CoCreateInstance(&CLSID_SystemDeviceEnum, None, CLSCTX_INPROC_SERVER)?;
        let mut monikers = None;
        list.CreateClassEnumerator(&CLSID_VideoInputDeviceCategory, &mut monikers, 0)?;
        // Nothing comes back when there is no camera at all.
        let Some(monikers) = monikers else { return Ok(found) };
        let context = CreateBindCtx(0)?;
        loop {
            let mut next = [None];
            if monikers.Next(&mut next, None) != HRESULT(0) {
                return Ok(found);
            }
            let [Some(moniker)] = next else { continue };
            let Ok(raw) = moniker.GetDisplayName(&context, None) else { continue };
            let link = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            let Some(link) = link.ok().filter(|l| is_directshow(l)) else { continue };
            let mut name = VARIANT::default();
            let Ok(bag) = moniker.BindToStorage::<_, _, IPropertyBag>(&context, None) else { continue };
            if bag.Read(w!("FriendlyName"), &mut name, None).is_ok() {
                found.push((CameraInfo { name: name.to_string(), link }, moniker));
            }
        }
    }
}

/// The software cameras, except our own.
pub fn cameras() -> Vec<CameraInfo> {
    devices().unwrap_or_default().into_iter().map(|(info, _)| info).filter(|c| !c.name.starts_with(crate::APP_NAME)).collect()
}

fn pin(filter: &IBaseFilter, wanted: PIN_DIRECTION) -> Result<IPin> {
    // SAFETY: Plain enumeration of a live filter.
    unsafe {
        let pins = filter.EnumPins()?;
        loop {
            let mut next = [None];
            if pins.Next(&mut next, None) != HRESULT(0) {
                bail!("the camera has no picture output");
            }
            if let [Some(pin)] = next
                && pin.QueryDirection()? == wanted
            {
                return Ok(pin);
            }
        }
    }
}

/// The formats we can use, best first.
fn formats(output: &IPin) -> Result<Vec<Kind>> {
    let plain = [MFVideoFormat_NV12, MFVideoFormat_YUY2, MFVideoFormat_I420, MFVideoFormat_IYUV, MFVideoFormat_YV12, MFVideoFormat_UYVY, MFVideoFormat_MJPG, MFVideoFormat_RGB32, MFVideoFormat_ARGB32, MFVideoFormat_RGB24];
    let mut found = Vec::new();
    // SAFETY: Every media type handed out belongs to us and is freed by `Kind`.
    unsafe {
        let list = output.EnumMediaTypes()?;
        loop {
            let mut next = [std::ptr::null_mut()];
            if list.Next(&mut next, None) != HRESULT(0) || next[0].is_null() {
                break;
            }
            let kind = Kind(next[0]);
            let Ok(format) = kind.media_foundation() else { continue };
            let (Ok(subtype), Ok(size)) = (format.GetGUID(&MF_MT_SUBTYPE), format.GetUINT64(&MF_MT_FRAME_SIZE)) else { continue };
            let Some(order) = plain.iter().position(|p| *p == subtype) else { continue };
            let rate = format.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(30 << 32 | 1);
            let fps = (rate >> 32) as f32 / (rate as u32).max(1) as f32;
            // The order only decides between formats that are equally good otherwise.
            found.push((score((size >> 32) as u32, size as u32, fps) * 100 - order as i64, kind));
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    Ok(found.into_iter().map(|f| f.1).collect())
}

pub struct Camera {
    control: IMediaControl,
    grabber: ISampleGrabber,
    mail: Arc<Mail>,
    /// `None` when the camera sends JPEG pictures.
    convert: Option<Converter>,
    last: Instant,
}

impl Camera {
    pub fn open(link: &str) -> Result<Self> {
        let (_, moniker) = devices()?.into_iter().find(|(c, _)| c.link == link).context("camera is not installed any more")?;
        // SAFETY: Standard filter graph setup with live interfaces.
        unsafe {
            let graph: IGraphBuilder = CoCreateInstance(&CLSID_FilterGraph, None, CLSCTX_INPROC_SERVER)?;
            let source: IBaseFilter = moniker.BindToObject(&CreateBindCtx(0)?, None).context("the camera's plugin does not load")?;
            let middle: IBaseFilter = CoCreateInstance(&SAMPLE_GRABBER, None, CLSCTX_INPROC_SERVER)?;
            let end: IBaseFilter = CoCreateInstance(&NULL_RENDERER, None, CLSCTX_INPROC_SERVER)?;
            for (filter, name) in [(&source, w!("camera")), (&middle, w!("grabber")), (&end, w!("end"))] {
                graph.AddFilter(filter, name)?;
            }
            let (output, input) = (pin(&source, PINDIR_OUTPUT)?, pin(&middle, PINDIR_INPUT)?);
            let connected = formats(&output)?.iter().any(|kind| {
                // Some cameras go by this setting, others by the connection.
                if let Ok(config) = output.cast::<IAMStreamConfig>() {
                    let _ = config.SetFormat(kind.0);
                }
                graph.ConnectDirect(&output, &input, Some(kind.0.cast_const())).is_ok()
            });
            if !connected {
                bail!("the camera offers no usable picture format");
            }
            graph.ConnectDirect(&pin(&middle, PINDIR_OUTPUT)?, &pin(&end, PINDIR_INPUT)?, None)?;

            let grabber: ISampleGrabber = middle.cast()?;
            let mut kind = AM_MEDIA_TYPE::default();
            grabber.GetConnectedMediaType(&mut kind).ok()?;
            let format = MFCreateMediaType()?;
            let result = MFInitMediaTypeFromAMMediaType(&format, &kind);
            clear(&mut kind);
            result?;
            let convert = if format.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_MJPG {
                None
            } else {
                let mut convert = Converter::new(None)?;
                convert.agree(&format)?;
                Some(convert)
            };

            let mail = Arc::new(Mail::default());
            let receiver: ISampleGrabberCB = Receiver(mail.clone()).into();
            grabber.SetBufferSamples(false.into()).ok()?;
            // The grabber keeps its own reference. 1 asks for `BufferCB`.
            grabber.SetCallback(receiver.as_raw(), 1).ok()?;
            // Without a clock nothing holds pictures back until their time has come.
            graph.cast::<IMediaFilter>()?.SetSyncSource(None)?;
            let control: IMediaControl = graph.cast()?;
            let camera = Self { control, grabber, mail, convert, last: Instant::now() };
            camera.control.Run().context("the camera does not start")?;
            Ok(camera)
        }
    }

    /// Waits a moment for the newest picture.
    pub fn next_picture(&mut self) -> Result<Option<Picture>> {
        let slot = self.mail.data.lock().unwrap_or_else(PoisonError::into_inner);
        let data = self.mail.arrived.wait_timeout_while(slot, Duration::from_millis(100), |d| d.is_none()).unwrap_or_else(PoisonError::into_inner).0.take();
        let Some(data) = data else {
            if self.last.elapsed() > PATIENCE {
                bail!("the camera sends no picture");
            }
            return Ok(None);
        };
        self.last = Instant::now();
        match &mut self.convert {
            Some(convert) => convert.convert(&transform::sample(&data, 0)?),
            None => transform::jpeg(&data).map(Some),
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: Live interfaces; the receiver is let go only after the last picture.
        unsafe {
            let _ = self.control.Stop();
            let _ = self.grabber.SetCallback(std::ptr::null_mut(), 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera's own description of its format, as DirectShow passes it: positive heights mean
    /// bottom-up rows for RGB, and nothing at all for the video formats.
    fn described(subtype: GUID, code: u32, bits: u16, height: i32) -> Result<IMFMediaType> {
        let mut format = vec![0_u8; 88];
        format[40..48].copy_from_slice(&333_333_i64.to_le_bytes());
        format[48..52].copy_from_slice(&40_u32.to_le_bytes());
        format[52..56].copy_from_slice(&64_i32.to_le_bytes());
        format[56..60].copy_from_slice(&height.to_le_bytes());
        format[60..62].copy_from_slice(&1_u16.to_le_bytes());
        format[62..64].copy_from_slice(&bits.to_le_bytes());
        format[64..68].copy_from_slice(&code.to_le_bytes());
        let size = 64 * 48 * u32::from(bits) / 8;
        format[68..72].copy_from_slice(&size.to_le_bytes());
        let kind = AM_MEDIA_TYPE {
            majortype: MFMediaType_Video,
            subtype,
            bFixedSizeSamples: true.into(),
            lSampleSize: size,
            formattype: GUID::from_u128(0x05589f80_c356_11ce_bf01_00aa0055595a),
            cbFormat: 88,
            pbFormat: format.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: The format outlives the call, which copies it.
        unsafe {
            let made = MFCreateMediaType()?;
            MFInitMediaTypeFromAMMediaType(&made, &kind)?;
            Ok(made)
        }
    }

    #[test]
    fn pictures_stand_upright() -> Result<()> {
        crate::capture::init_thread()?;
        // White above, black below.
        let halves = |white: &[u8], black: &[u8], row: usize, rows: usize| [white.repeat(row / white.len() * rows / 2), black.repeat(row / black.len() * rows / 2)].concat();
        let planar = [halves(&[235], &[16], 64, 48), vec![128; 64 * 24]].concat();
        let rgb = halves(&[255; 4], &[0; 4], 256, 48);
        let upside_down: Vec<u8> = rgb.chunks(256).rev().flatten().copied().collect();
        let code = |c: &[u8; 4]| u32::from_le_bytes(*c);
        const RGB32: GUID = GUID::from_u128(0xe436eb7e_524f_11ce_9f53_0020af0ba770);
        let mut wrong = Vec::new();
        for (name, subtype, code, bits, height, bytes) in [
            ("NV12", MFVideoFormat_NV12, code(b"NV12"), 12, 48, &planar),
            ("NV12, negative", MFVideoFormat_NV12, code(b"NV12"), 12, -48, &planar),
            ("I420", MFVideoFormat_I420, code(b"I420"), 12, 48, &planar),
            ("YUY2", MFVideoFormat_YUY2, code(b"YUY2"), 16, 48, &halves(&[235, 128], &[16, 128], 128, 48)),
            ("RGB32, top-down", RGB32, 0, 32, -48, &rgb),
            ("RGB32, bottom-up", RGB32, 0, 32, 48, &upside_down),
        ] {
            let format = described(subtype, code, bits, height)?;
            // SAFETY: Plain query of a live type.
            let stride = unsafe { format.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.ok().map(|s| s as i32);
            let mut convert = Converter::new(None)?;
            convert.agree(&format)?;
            let Some(Picture::Sample(sample, 64, 48)) = convert.convert(&transform::sample(bytes, 0)?)? else { bail!("no picture") };
            // SAFETY: The locked bytes are only read before unlocking.
            let (top, bottom) = unsafe {
                let flat = sample.ConvertToContiguousBuffer()?;
                let mut data = std::ptr::null_mut();
                flat.Lock(&mut data, None, None)?;
                let ends = (*data.add(4 * 256 + 128), *data.add(43 * 256 + 128));
                flat.Unlock()?;
                ends
            };
            println!("{name}: stride {stride:?}, top {top}, bottom {bottom}");
            if top < 200 || bottom > 50 {
                wrong.push(name);
            }
        }
        assert!(wrong.is_empty(), "upside down: {wrong:?}");
        Ok(())
    }
}
