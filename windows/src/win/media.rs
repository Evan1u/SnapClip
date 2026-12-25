//! Media Foundation: writing MP4 files and reading cameras.
//!
//! Its functions are looked up when a recording starts instead of being linked.
//! The N editions of Windows come without them, and the rest of the program has
//! to start there too.

use crate::core::lang::tr;
use crate::core::record::*;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::*;

type Out = *mut *mut c_void;

struct Mf {
    media_type: unsafe extern "system" fn(Out) -> HRESULT,
    buffer: unsafe extern "system" fn(u32, Out) -> HRESULT,
    sample: unsafe extern "system" fn(Out) -> HRESULT,
    attributes: unsafe extern "system" fn(Out, u32) -> HRESULT,
    sink_writer: unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, Out) -> HRESULT,
    source_reader: unsafe extern "system" fn(*mut c_void, *mut c_void, Out) -> HRESULT,
    devices: unsafe extern "system" fn(*mut c_void, *mut *mut Option<IMFActivate>, *mut u32) -> HRESULT,
}

fn mf() -> Result<&'static Mf> {
    static MF: OnceLock<Option<Mf>> = OnceLock::new();
    let load = || unsafe {
        let dll = |name| LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok();
        let (plat, io, mf) = (dll(w!("mfplat.dll"))?, dll(w!("mfreadwrite.dll"))?, dll(w!("mf.dll"))?);
        // The types follow from the declarations above.
        macro_rules! find {
            ($dll:expr, $name:literal) => {
                std::mem::transmute(GetProcAddress($dll, s!($name))?)
            };
        }
        let start: unsafe extern "system" fn(u32, u32) -> HRESULT = find!(plat, "MFStartup");
        start(MF_VERSION, MFSTARTUP_LITE).ok().ok()?;
        Some(Mf {
            media_type: find!(plat, "MFCreateMediaType"),
            buffer: find!(plat, "MFCreateMemoryBuffer"),
            sample: find!(plat, "MFCreateSample"),
            attributes: find!(plat, "MFCreateAttributes"),
            sink_writer: find!(io, "MFCreateSinkWriterFromURL"),
            source_reader: find!(io, "MFCreateSourceReaderFromMediaSource"),
            devices: find!(mf, "MFEnumDeviceSources"),
        })
    };
    MF.get_or_init(load).as_ref().ok_or_else(|| {
        let text = tr(
            "这台电脑缺少 Windows 媒体功能包，请在“设置 → 应用 → 可选功能”里添加",
            "Windows' Media Feature Pack is missing. Add it in Settings > Apps > Optional features",
        );
        Error::new(E_NOTIMPL, text)
    })
}

/// Calls a function that returns an object through its last argument.
fn made<T: Interface>(f: impl FnOnce(Out) -> HRESULT) -> Result<T> {
    let mut p = null_mut();
    unsafe { f(&mut p).and_then(|| Type::from_abi(p)) }
}

fn attributes(n: u32) -> Result<IMFAttributes> {
    let mf = mf()?;
    made(|p| unsafe { (mf.attributes)(p, n) })
}

fn media_type(major: GUID, sub: GUID) -> Result<IMFMediaType> {
    let mf = mf()?;
    let t: IMFMediaType = made(|p| unsafe { (mf.media_type)(p) })?;
    unsafe {
        t.SetGUID(&MF_MT_MAJOR_TYPE, &major)?;
        t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
    }
    Ok(t)
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

// MARK: MP4

pub struct Mp4 {
    path: PathBuf,
    writer: IMFSinkWriter,
    from: (u32, u32),
    size: (u32, u32),
    video: u32,
    sound: Option<u32>,
    /// The latest picture as the encoder wants it.
    nv12: Vec<u8>,
}

impl Mp4 {
    /// Tries the graphics card first, then the encoder that comes with Windows,
    /// and at last a size that every encoder takes. Each try gets a file of its
    /// own in `folder`, because a failed one may stay open for a while.
    pub fn new(folder: &Path, w: u32, h: u32, sound: bool, hardware: bool) -> Result<Mp4> {
        let size = video_size(w, h);
        // Graphics cards refuse small pictures, some only after a while.
        let hardware = hardware && size.0.min(size.1) >= 256;
        let k = (1920.0 / size.0.max(size.1) as f32).min(1.0);
        let safe = ((size.0 as f32 * k) as u32 / 2 * 2, (size.1 as f32 * k) as u32 / 2 * 2);
        let first = if hardware { Mp4::open(folder, (w, h), size, sound, true) } else { Err(E_FAIL.into()) };
        first
            .or_else(|_| Mp4::open(folder, (w, h), size, sound, false))
            .or_else(|e| if safe == size { Err(e) } else { Mp4::open(folder, (w, h), safe, sound, false) })
    }

    fn open(folder: &Path, from: (u32, u32), size: (u32, u32), sound: bool, hardware: bool) -> Result<Mp4> {
        let mf = mf()?;
        let (w, h) = size;
        let options = attributes(2)?;
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let path = folder.join(format!("{}.mp4", COUNT.fetch_add(1, Ordering::Relaxed)));
        let url = HSTRING::from(path.as_path());
        unsafe {
            options.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware as u32)?;
            options.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let writer: IMFSinkWriter =
                made(|p| (mf.sink_writer)(PCWSTR(url.as_ptr()), null_mut(), options.as_raw(), p))?;

            let describe = |t: &IMFMediaType| -> Result<()> {
                t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
                t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)
            };
            let out = media_type(MFMediaType_Video, MFVideoFormat_H264)?;
            describe(&out)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate(w, h))?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            let video = writer.AddStream(&out)?;
            let raw = media_type(MFMediaType_Video, MFVideoFormat_NV12)?;
            describe(&raw)?;
            raw.SetUINT32(&MF_MT_DEFAULT_STRIDE, w)?;
            writer.SetInputMediaType(video, &raw, None)?;

            let sound = if sound {
                let describe = |sub: GUID, bytes: u32| -> Result<IMFMediaType> {
                    let t = media_type(MFMediaType_Audio, sub)?;
                    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
                    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
                    Ok(t)
                };
                let sound = writer.AddStream(&describe(MFAudioFormat_AAC, 20000)?)?;
                let raw = describe(MFAudioFormat_PCM, RATE as u32 * 4)?;
                raw.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                writer.SetInputMediaType(sound, &raw, None)?;
                Some(sound)
            } else {
                None
            };
            writer.BeginWriting()?;
            let nv12 = vec![0; w as usize * h as usize * 3 / 2];
            Ok(Mp4 { path, writer, from, size, video, sound, nv12 })
        }
    }

    /// Without a new picture the previous one is shown again.
    pub fn picture(&mut self, bgra: Option<&[u8]>, at: i64, long: i64) -> Result<()> {
        let (w, h) = self.size;
        if let Some(px) = bgra {
            if self.size == self.from {
                to_nv12(px, w, h, &mut self.nv12);
            } else {
                to_nv12(&shrink(px, self.from.0, self.from.1, self.size), w, h, &mut self.nv12);
            }
        }
        self.write(self.video, &self.nv12, at, long)
    }

    /// 16 bit stereo, starting at frame `from`.
    pub fn sound(&mut self, from: i64, samples: &[i16]) -> Result<()> {
        let Some(stream) = self.sound.filter(|_| !samples.is_empty()) else { return Ok(()) };
        let bytes = unsafe { std::slice::from_raw_parts(samples.as_ptr() as *const u8, samples.len() * 2) };
        let time = |frame: i64| frame * SECOND / RATE;
        let end = from + samples.len() as i64 / 2;
        self.write(stream, bytes, time(from), time(end) - time(from))
    }

    fn write(&self, stream: u32, data: &[u8], at: i64, long: i64) -> Result<()> {
        let mf = mf()?;
        unsafe {
            let buffer: IMFMediaBuffer = made(|p| (mf.buffer)(data.len() as u32, p))?;
            let mut to = null_mut();
            buffer.Lock(&mut to, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(data.len() as u32)?;
            let sample: IMFSample = made(|p| (mf.sample)(p))?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(at)?;
            sample.SetSampleDuration(long)?;
            self.writer.WriteSample(stream, &sample)
        }
    }

    pub fn finish(self) -> Result<PathBuf> {
        unsafe { self.writer.Finalize()? };
        Ok(self.path)
    }
}

// MARK: cameras

/// Cameras with their lasting names and the ones to show.
pub fn cameras() -> Vec<(String, String)> {
    let list = activates().unwrap_or_default();
    list.iter().filter_map(|a| Some((text(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)?, text(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?))).collect()
}

fn text(a: &IMFActivate, key: &GUID) -> Option<String> {
    let (mut s, mut n) = (PWSTR::null(), 0);
    unsafe {
        a.GetAllocatedString(key, &mut s, &mut n).ok()?;
        let out = s.to_string().ok();
        CoTaskMemFree(Some(s.0 as *const _));
        out
    }
}

fn activates() -> Result<Vec<IMFActivate>> {
    let mf = mf()?;
    let want = attributes(1)?;
    unsafe {
        want.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        let (mut list, mut n) = (null_mut(), 0);
        (mf.devices)(want.as_raw(), &mut list, &mut n).ok()?;
        let out = (0..n as usize).filter_map(|i| (*list.add(i)).take()).collect();
        CoTaskMemFree(Some(list as *const _));
        Ok(out)
    }
}

/// Reads pictures from a camera, on the thread that opened it.
pub struct Reader {
    source: IMFMediaSource,
    reader: IMFSourceReader,
    size: (u32, u32),
}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

impl Reader {
    /// An unknown name opens the first camera.
    pub fn open(id: &str) -> Result<Reader> {
        let mf = mf()?;
        let list = activates()?;
        let known = |a: &&IMFActivate| text(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK).is_some_and(|s| s == id);
        let Some(device) = list.iter().find(known).or(list.first()) else {
            return Err(Error::new(E_FAIL, tr("没有找到摄像头", "No camera found")));
        };
        let options = attributes(1)?;
        unsafe {
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let source: IMFMediaSource = device.ActivateObject()?;
            let reader: IMFSourceReader = made(|p| (mf.source_reader)(source.as_raw(), options.as_raw(), p))?;
            let mut out = Reader { source, reader, size: (0, 0) };
            out.choose()?;
            Ok(out)
        }
    }

    /// The smallest picture that is still sharp in the bubble, if it is smooth.
    unsafe fn choose(&mut self) -> Result<()> {
        unsafe {
            let mut best: Option<(u32, IMFMediaType)> = None;
            for i in 0.. {
                let Ok(t) = self.reader.GetNativeMediaType(VIDEO, i) else { break };
                let (size, rate) = (t.GetUINT64(&MF_MT_FRAME_SIZE)?, t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
                let fps = (rate >> 32) as f32 / (rate as u32).max(1) as f32;
                let lines = size as u32;
                let cost = lines.abs_diff(720) + if fps < 24.0 { 10_000 } else { 0 };
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, t));
                }
            }
            if let Some((_, t)) = best {
                self.reader.SetCurrentMediaType(VIDEO, None, &t)?;
            }
            self.reader.SetCurrentMediaType(VIDEO, None, &media_type(MFMediaType_Video, MFVideoFormat_RGB32)?)?;
            self.measure()
        }
    }

    fn measure(&mut self) -> Result<()> {
        let size = unsafe { self.reader.GetCurrentMediaType(VIDEO)?.GetUINT64(&MF_MT_FRAME_SIZE)? };
        self.size = ((size >> 32) as u32, size as u32);
        Ok(())
    }

    /// Waits for the next picture: BGRA, top row first.
    pub fn read(&mut self) -> Result<Option<(u32, u32, Vec<u8>)>> {
        let (mut flags, mut sample) = (0u32, None);
        unsafe {
            self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            let ended = MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0;
            if flags & ended as u32 != 0 {
                return Err(E_FAIL.into());
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                self.measure()?;
            }
            let Some(sample) = sample else { return Ok(None) };
            let (w, h) = self.size;
            let buffer = sample.ConvertToContiguousBuffer()?;
            let row = w as usize * 4;
            let mut out = Vec::with_capacity(row * h as usize);
            // Rows may be stored bottom up; this interface knows.
            if let Ok(flat) = buffer.cast::<IMF2DBuffer>() {
                let (mut first, mut pitch) = (null_mut(), 0);
                flat.Lock2D(&mut first, &mut pitch)?;
                for y in 0..h as isize {
                    out.extend_from_slice(std::slice::from_raw_parts(first.offset(y * pitch as isize), row));
                }
                flat.Unlock2D()?;
            } else {
                let stride = self.reader.GetCurrentMediaType(VIDEO)?.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(row as u32) as i32;
                let (mut data, mut len) = (null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut len))?;
                let whole = std::slice::from_raw_parts(data, len as usize);
                let rows = whole.chunks_exact(stride.unsigned_abs() as usize).take(h as usize);
                if stride < 0 {
                    rows.rev().for_each(|r| out.extend_from_slice(&r[..row]));
                } else {
                    rows.for_each(|r| out.extend_from_slice(&r[..row]));
                }
                buffer.Unlock()?;
            }
            Ok((out.len() == row * h as usize && w > 0).then_some((w, h, out)))
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Turns the light of the camera off right away.
        unsafe {
            let _ = self.source.Shutdown();
        }
    }
}
