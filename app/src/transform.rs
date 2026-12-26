//! Turning camera pictures into BGRA with the transforms of Media Foundation, on the graphics card where possible.

use std::mem::ManuallyDrop;

use anyhow::{Context as _, Result};
use windows::Win32::Foundation::RECT;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::Interface;

use crate::gpu::Gpu;

/// One picture, in the form the decoder left it.
pub enum Picture {
    Sample(IMFSample, u32, u32),
    /// Pixels in BGRA order. Both with width and height.
    Pixels(Vec<u8>, u32, u32),
}

/// A Media Foundation transform that is fed and emptied by hand.
pub struct Step(pub IMFTransform);

impl Step {
    pub fn feed(&self, sample: &IMFSample) -> Result<()> {
        // SAFETY: Live interfaces.
        unsafe { self.0.ProcessInput(0, sample, 0)? };
        Ok(())
    }

    /// `Err` with `MF_E_TRANSFORM_STREAM_CHANGE` asks for a new output type.
    pub fn take(&self) -> windows::core::Result<Option<IMFSample>> {
        // SAFETY: The sample and events are taken out of the structure exactly once.
        unsafe {
            let info = self.0.GetOutputStreamInfo(0)?;
            let own = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 == 0;
            let room = if own {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateAlignedMemoryBuffer(info.cbSize, info.cbAlignment.max(16) - 1)?)?;
                Some(sample)
            } else {
                None
            };
            let mut output = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(room), ..Default::default() }];
            let mut status = 0;
            let result = self.0.ProcessOutput(0, &mut output, &mut status);
            let sample = ManuallyDrop::take(&mut output[0].pSample);
            drop(ManuallyDrop::take(&mut output[0].pEvents));
            match result {
                Ok(()) => Ok(sample),
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
                Err(e) => Err(e),
            }
        }
    }

    pub fn start(&self) -> Result<()> {
        // SAFETY: Live interface.
        unsafe {
            self.0.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            self.0.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }
        Ok(())
    }
}

/// Lets transforms work on our graphics device.
pub fn manager(gpu: &Gpu) -> Result<IMFDXGIDeviceManager> {
    let (mut token, mut manager) = (0, None);
    // SAFETY: Valid out pointers and a live device.
    unsafe {
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager: IMFDXGIDeviceManager = manager.context("device manager")?;
        manager.ResetDevice(&gpu.device, token)?;
        Ok(manager)
    }
}

/// Wraps a copy of `data` for a transform. `time` is in units of 100 ns.
pub fn sample(data: &[u8], time: i64) -> Result<IMFSample> {
    // SAFETY: The buffer is exactly as long as the data and unlocked after the copy.
    unsafe {
        let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut start = std::ptr::null_mut();
        buffer.Lock(&mut start, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), start, data.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(data.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        Ok(sample)
    }
}

pub fn jpeg(data: &[u8]) -> Result<Picture> {
    let mut image = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).context("broken picture")?.into_rgba8();
    image.pixels_mut().for_each(|p| p.0.swap(0, 2));
    let (w, h) = image.dimensions();
    Ok(Picture::Pixels(image.into_raw(), w, h))
}

/// Any plain picture format in, BGRA out.
pub struct Converter {
    step: Step,
    /// Of the converted pictures.
    size: (u32, u32),
    /// Set while working on the graphics card, which takes only pictures that are already there.
    manager: Option<IMFDXGIDeviceManager>,
    raw: Option<IMFMediaType>,
}

impl Converter {
    /// Without a manager it works in ordinary memory.
    pub fn new(manager: Option<IMFDXGIDeviceManager>) -> Result<Self> {
        // SAFETY: Standard transform setup with live interfaces.
        unsafe {
            let step = Step(CoCreateInstance(&CLSID_VideoProcessorMFT, None, CLSCTX_INPROC_SERVER)?);
            let manager = manager.filter(|m| step.0.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, m.as_raw() as usize).is_ok());
            Ok(Self { step, size: (0, 0), manager, raw: None })
        }
    }

    /// Prepares for pictures of the format `raw`.
    pub fn agree(&mut self, raw: &IMFMediaType) -> Result<()> {
        // SAFETY: Live interfaces; `RECT` outlives the call.
        unsafe {
            // Before the first packet the size is only a guess, or missing.
            let Ok(size) = raw.GetUINT64(&MF_MT_FRAME_SIZE) else { return Ok(()) };
            let (mut width, mut height) = ((size >> 32) as u32, size as u32);
            let mut area = MFVideoArea::default();
            let bytes = std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
            if raw.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).is_ok() && area.Area.cx > 0 && area.Area.cy > 0 {
                (width, height) = (area.Area.cx as u32, area.Area.cy as u32);
            }
            let (left, top) = (i32::from(area.OffsetX.value), i32::from(area.OffsetY.value));
            let visible = RECT { left, top, right: left + width as i32, bottom: top + height as i32 };
            // Some recorders store wide pictures squeezed.
            let shape = raw.GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO).unwrap_or(1 << 32 | 1);
            let (across, down) = ((shape >> 32).max(1), (shape & 0xFFFF_FFFF).max(1));
            let wide = ((u64::from(width) * across / down).clamp(16, 8192) as u32).next_multiple_of(2);
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_ARGB32)?;
            output.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            output.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(wide) << 32 | u64::from(height))?;
            // Otherwise pictures in ordinary memory come out upside down, as was usual for RGB.
            output.SetUINT32(&MF_MT_DEFAULT_STRIDE, wide * 4)?;
            // The conversion ignores a colour description with gaps. Cameras that send none mean the usual one for their size.
            let input = MFCreateMediaType()?;
            raw.CopyAllItems(&input)?;
            let old = match input.GetUINT32(&MF_MT_YUV_MATRIX) {
                Ok(matrix) if matrix != 0 => matrix == MFVideoTransferMatrix_BT601.0 as u32,
                _ => height < 720,
            };
            let usual = [
                (MF_MT_YUV_MATRIX, if old { MFVideoTransferMatrix_BT601.0 } else { MFVideoTransferMatrix_BT709.0 }),
                (MF_MT_VIDEO_PRIMARIES, if old { MFVideoPrimaries_SMPTE170M.0 } else { MFVideoPrimaries_BT709.0 }),
                (MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0),
                (MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0),
            ];
            let rgb = [MFVideoFormat_RGB32, MFVideoFormat_ARGB32, MFVideoFormat_RGB24].contains(&raw.GetGUID(&MF_MT_SUBTYPE)?);
            for (key, value) in usual {
                if !rgb && input.GetUINT32(&key).unwrap_or(0) == 0 {
                    input.SetUINT32(&key, value as u32)?;
                }
            }
            self.step.0.SetInputType(0, &input, 0)?;
            self.step.0.SetOutputType(0, &output, 0)?;
            self.step.0.cast::<IMFVideoProcessorControl>()?.SetSourceRectangle(Some(&visible))?;
            (self.size, self.raw) = ((wide, height), Some(raw.clone()));
            self.step.start()
        }
    }

    pub fn convert(&mut self, sample: &IMFSample) -> Result<Option<Picture>> {
        // SAFETY: Live sample with at least one buffer.
        let on_card = unsafe { sample.GetBufferByIndex(0)? }.cast::<IMFDXGIBuffer>().is_ok();
        // A decoder may fall back to ordinary memory at any time.
        if self.manager.is_some() && !on_card
            && let Some(raw) = self.raw.take()
        {
            *self = Self::new(None)?;
            self.agree(&raw)?;
        }
        self.step.feed(sample)?;
        Ok(self.step.take()?.map(|s| Picture::Sample(s, self.size.0, self.size.1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures from ordinary memory work whether or not the converter expected them on the graphics card.
    #[test]
    fn pictures_from_memory_are_converted() -> Result<()> {
        crate::capture::init_thread()?;
        let gpu = Gpu::new()?;
        for (subtype, bytes, wanted) in [
            // Red in BT.601, as brightness then two colours.
            (MFVideoFormat_NV12, [vec![81; 64 * 48], [90, 240].repeat(32 * 24)].concat(), [0, 0, 255]),
            // Colours of a screen are not stretched like video.
            (MFVideoFormat_RGB32, [16, 128, 235, 0].repeat(64 * 48), [16, 128, 235]),
        ] {
            for manager in [None, Some(manager(&gpu)?)] {
                let mut convert = Converter::new(manager)?;
                // SAFETY: Live interfaces; the locked bytes are only read before unlocking.
                let pixel = unsafe {
                    let raw = MFCreateMediaType()?;
                    raw.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                    raw.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
                    raw.SetUINT64(&MF_MT_FRAME_SIZE, 64 << 32 | 48)?;
                    raw.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                    convert.agree(&raw)?;
                    let Some(Picture::Sample(sample, 64, 48)) = convert.convert(&sample(&bytes, 0)?)? else { anyhow::bail!("no picture") };
                    let flat = sample.ConvertToContiguousBuffer()?;
                    let mut data = std::ptr::null_mut();
                    flat.Lock(&mut data, None, None)?;
                    let pixel: [u8; 3] = std::array::from_fn(|c| *data.add(24 * 64 * 4 + 32 * 4 + c));
                    flat.Unlock()?;
                    pixel
                };
                assert!((0..3).all(|c| i32::from(pixel[c]).abs_diff(wanted[c]) < 8), "{pixel:?} instead of {wanted:?}");
            }
        }
        Ok(())
    }
}
