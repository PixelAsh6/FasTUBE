//! Hardware H.264 decode through Media Foundation, the GPU's own decoder.
//!
//! The software decoder (openh264) spends a whole CPU core on a song's
//! animated cover: every frame of the loop is decoded on a thread of its own,
//! and the picture then goes to the GPU as a texture. Media Foundation's
//! hardware transform does the same work on the GPU's fixed-function decoder,
//! which is free by comparison: the CPU hands over the bytes and takes back
//! the finished picture.
//!
//! Media Foundation reads a whole file, so the clip's bytes (its init segment
//! and its media segments) go to a temporary file first, and the reader reads
//! that. The picture comes back as NV12 in system memory, which is turned into
//! the same RGBA the software path produces.

use std::path::PathBuf;

use windows::core::GUID;
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaBuffer, IMFSourceReader, IMFTransform,
    MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFCreateSample,
    MFT_ENUM_FLAG_HARDWARE,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED,
};

/// The decoder's picture: the same numbers the software path hands over.
pub struct HwFrame {
    pub width: usize,
    pub height: usize,
    /// The picture, top row first, 4 bytes a pixel.
    pub rgba: Vec<u8>,
}

/// A hardware decoder for one clip.
pub struct HwDecoder {
    transform: IMFTransform,
    reader: IMFSourceReader,
    /// The temporary file the clip sits in while it plays.
    file: PathBuf,
    width: usize,
    height: usize,
    /// The samples handed to the transform so far.
    sent: usize,
}

impl HwDecoder {
    /// A decoder for the clip in `init` + `segments`, or `None` when this
    /// machine has no hardware H.264 decoder: the software decoder then does
    /// the work, as before.
    pub fn new(init: &[u8], segments: &[Vec<u8>], width: u32, height: u32) -> Option<Self> {
        // Media Foundation wants COM on this thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };

        // The clip as a file: the reader walks it as a normal MP4.
        let file = std::env::temp_dir().join(format!(
            "fastube-hw-{}-{:?}.mp4",
            std::process::id(),
            std::thread::current().id()
        ));
        {
            let mut f = std::fs::File::create(&file).ok()?;
            use std::io::Write;
            f.write_all(init).ok()?;
            for s in segments {
                f.write_all(s).ok()?;
            }
            f.flush().ok()?;
        }
        let url = windows::core::HSTRING::from(format!("file:///{}", file.display()));
        let attrs: Option<IMFAttributes> = unsafe {
            let mut a = None;
            MFCreateAttributes(&mut a, 0).ok()?;
            a
        };
        let reader: IMFSourceReader = unsafe { MFCreateSourceReaderFromURL(&url, attrs.as_ref()) }.ok()?;

        // The transform: hardware H.264 in, NV12 out (what the GPU's decoder
        // hands back without a copy onto the GPU).
        let mut activates: Vec<IMFActivate> = Vec::new();
        unsafe { enumerate_hardware_activates(&mut activates)? };
        let transform: IMFTransform = unsafe { activates.into_iter().next()?.ActivateObject() }.ok()?;

        // The input: H.264 in the MP4's own shape, as the header says.
        let input_type = unsafe { MFCreateMediaType() }.ok()?;
        unsafe {
            use windows::Win32::Media::MediaFoundation::{
                MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
            };
            input_type.SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIATYPE_VIDEO)?;
            input_type.SetGUID(&MF_MT_SUBTYPE, &GUID_MEDIASUBTYPE_H264)?;
            input_type.SetUINT32(&MF_MT_FRAME_SIZE, (width as u64) << 32 | height as u64)?;
            transform.SetInputType(0, &input_type, 0)?;
        }
        .ok()?;

        // The output: NV12, the format the hardware decoder gives.
        let output_type = unsafe { MFCreateMediaType() }.ok()?;
        unsafe {
            use windows::Win32::Media::MediaFoundation::{MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE};
            output_type.SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIATYPE_VIDEO)?;
            output_type.SetGUID(&MF_MT_SUBTYPE, &GUID_MEDIASUBTYPE_NV12)?;
            transform.SetOutputType(0, &output_type, 0)?;
        }
        .ok()?;

        Some(Self {
            transform,
            reader,
            file,
            width: width as usize,
            height: height as usize,
            sent: 0,
        })
    }

    /// The next picture, or `None` when the stream is done.
    pub fn next_frame(&mut self) -> Option<HwFrame> {
        unsafe {
            // The next sample of the clip, as the reader gives it.
            let mut flags = 0u32;
            let mut sample: Option<windows::Win32::Media::MediaFoundation::IMFMediaSample> = None;
            self.reader
                .ReadSample(
                    windows::Win32::Media::MediaFoundation::MF_SOURCE_READER_FIRST_VIDEO_STREAM,
                    0,
                    &mut flags,
                    &mut None,
                    &mut sample,
                )
                .ok()?;
            let sample = sample?;

            // Into the transform.
            let input = IMFMediaBuffer::from(sample);
            let mut flags = 0u32;
            self.transform
                .ProcessInput(0, &input, &mut flags)
                .ok()?;

            // And the picture out.
            let mut out_flags = 0u32;
            let mut out: Option<windows::Win32::Media::MediaFoundation::IMFMediaSample> = None;
            self.transform
                .GetSample(&mut out_flags, &mut out)
                .ok()?;
            let out = out?;
            let buffer = out.ConvertToContiguousBuffer().ok()?;
            let (data, len) = buffer.Lock2().ok()?;
            let bytes = std::slice::from_raw_parts(data, len as usize).to_vec();
            let _ = buffer.Unlock2();

            let (w, h) = (self.width, self.height);
            let y_len = w * h;
            if bytes.len() < y_len {
                return None;
            }
            let mut rgba = Vec::with_capacity(w * h * 4);
            let u = &bytes[y_len..];
            let v = &bytes[y_len + (w * h / 4)..];
            for row in 0..h {
                for x in 0..w {
                    let luma = bytes[row * w + x] as i32;
                    let chroma = (x / 2) + (row / 2) * (w / 2);
                    let cb = u.get(chroma).copied().unwrap_or(128) as i32 - 128;
                    let cr = v.get(chroma).copied().unwrap_or(128) as i32 - 128;
                    let (r, g, b) = yuv_to_rgb(luma, cb, cr);
                    rgba.extend_from_slice(&[r, g, b, 255]);
                }
            }
            Some(HwFrame {
                width: w,
                height: h,
                rgba,
            })
        }
    }
}

impl Drop for HwDecoder {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// BT.709, the matrix YouTube's H.264 is at every size: full-range video.
fn yuv_to_rgb(y: i32, cb: i32, cr: i32) -> (u8, u8, u8) {
    let luma = y as f32;
    let (cb, cr) = (cb as f32, cr as f32);
    let r = luma + 1.5748 * cr;
    let g = luma - 0.1873 * cb - 0.4681 * cr;
    let b = luma + 1.8556 * cb;
    (
        r.clamp(0.0, 255.0) as u8,
        g.clamp(0.0, 255.0) as u8,
        b.clamp(0.0, 255.0) as u8,
    )
}

/// The hardware H.264 decoders this machine has.
unsafe fn enumerate_hardware_activates(out: &mut Vec<IMFActivate>) -> Option<()> {
    let mut raw: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count: u32 = 0;
    let category = GUID::from_u128(0x88d96a05_f192_4c38_9bec_f14289b14f8u128);
    let hr = windows::Win32::Media::MediaFoundation::MFTEnumEx(
        category,
        MFT_ENUM_FLAG_HARDWARE,
        None,
        None,
        &mut raw,
        &mut count,
    );
    if hr.is_err() || raw.is_null() {
        return None;
    }
    for i in 0..count as usize {
        if let Some(a) = (*raw.add(i)).clone() {
            out.push(a);
        }
    }
    CoTaskMemFree(Some(raw as *const _));
    Some(())
}

/// Video, H.264, NV12: Media Foundation's own GUIDs.
const GUID_MEDIATYPE_VIDEO: GUID = GUID::from_u128(0x73626176_0000_0010_8000_00aa00389b71u128);
const GUID_MEDIASUBTYPE_H264: GUID = GUID::from_u128(0x34363248_0000_0010_8000_00aa00389b71u128);
const GUID_MEDIASUBTYPE_NV12: GUID = GUID::from_u128(0x3231564e_0000_0010_8000_00aa00389b71u128);

/// Kept so the import stays used while the source reader settles.
#[allow(dead_code)]
fn _unused() {
    let _ = MFCreateSample;
}
