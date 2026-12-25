//! Sound for recordings: what the speakers play, and the microphone. Windows
//! converts both to 16 bit stereo at 48 kHz.

use super::sys;
use crate::core::record::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

#[derive(Clone, PartialEq)]
pub enum Source {
    Speaker,
    /// Empty means the default one.
    Mic(String),
}

/// One source during a recording.
#[derive(Default)]
pub struct Channel {
    pub track: Mutex<Track>,
    /// There is no such device, or Windows does not allow its use.
    pub broken: AtomicBool,
}

fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn id_of(d: &IMMDevice) -> Option<String> {
    unsafe {
        let s = d.GetId().ok()?;
        let out = s.to_string().ok();
        CoTaskMemFree(Some(s.0 as *const _));
        out
    }
}

/// Microphones with their lasting names and the ones to show.
pub fn microphones() -> Vec<(String, String)> {
    let list = || unsafe {
        let all = devices()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut out = Vec::new();
        for i in 0..all.GetCount()? {
            let d = all.Item(i)?;
            let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            out.extend(id_of(&d).map(|id| (id, name)));
        }
        Result::Ok(out)
    };
    list().unwrap_or_default()
}

/// Fills the track until `stop`. A device that goes away or changes, like a
/// headset being plugged in, is replaced by the new default one.
pub fn listen(source: Source, clock: Arc<Mutex<Clock>>, channel: Arc<Channel>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        while !stop.load(Ordering::Relaxed) {
            let r = capture(&source, &clock, &channel, &stop);
            channel.broken.store(r.is_err(), Ordering::Relaxed);
            for _ in 0..20 {
                if r.is_err() && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    })
}

fn capture(source: &Source, clock: &Mutex<Clock>, channel: &Channel, stop: &AtomicBool) -> Result<()> {
    unsafe {
        let all = devices()?;
        let (flow, id) = match source {
            Source::Speaker => (eRender, ""),
            Source::Mic(id) => (eCapture, id.as_str()),
        };
        let default = || all.GetDefaultAudioEndpoint(flow, eConsole);
        let chosen = if id.is_empty() { None } else { all.GetDevice(&HSTRING::from(id)).ok() };
        let chosen = chosen.filter(|d| d.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE));
        let follows_default = chosen.is_none();
        let device = chosen.map_or_else(default, Ok)?;
        let name = id_of(&device);

        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: RATE as u32 * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if *source == Source::Speaker {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SECOND / 5, 0, &format, None)?;
        let packets: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        channel.broken.store(false, Ordering::Relaxed);

        let mut checked = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            while packets.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags, mut at) = (std::ptr::null_mut(), 0u32, 0u32, 0u64);
                packets.GetBuffer(&mut data, &mut n, &mut flags, None, Some(&mut at))?;
                let long = n as i64 * SECOND / RATE;
                let wrong = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || at == 0;
                let at = if wrong { sys::ticks() - long } else { at as i64 };
                // Before the lock on the track: the writer takes them in this order.
                let place = clock.lock().unwrap().place(at);
                if let Some(t) = place {
                    let frame = t * RATE / SECOND;
                    let count = n as usize * 2;
                    let mut track = channel.track.lock().unwrap();
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                        track.put(frame, &vec![0; count]);
                    } else {
                        track.put(frame, std::slice::from_raw_parts(data as *const i16, count));
                    }
                }
                packets.ReleaseBuffer(n)?;
            }
            if follows_default && checked.elapsed() > Duration::from_secs(1) {
                checked = Instant::now();
                if default().ok().and_then(|d| id_of(&d)) != name {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = client.Stop();
        Ok(())
    }
}
