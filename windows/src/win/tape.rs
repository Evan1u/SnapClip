//! The recording itself: one thread takes pictures, mixes the sound and writes
//! the file. It knows nothing about windows.

use super::grab::Grab;
use super::media::Mp4;
use super::sound::{self, Channel, Source};
use super::sys;
use crate::core::gif::Gif;
use crate::core::history::Stamp;
use crate::core::lang::tr;
use crate::core::record::*;
use crate::trf;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::RECT;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::*;

type Outcome = Result<PathBuf, String>;

/// How long sound may take to arrive before it is written.
const LATE: i64 = SECOND / 5;
/// Encoders on graphics cards that cannot cope say so within this time.
const TRIAL: i64 = FPS as i64;

const RUN: u8 = 0;
const SAVE: u8 = 1;
const DISCARD: u8 = 2;

pub struct Job {
    pub area: RECT,
    pub scale: f32,
    pub options: Options,
    pub stamp: Stamp,
    /// Where the finished file goes.
    pub folder: PathBuf,
}

pub struct Tape {
    clock: Arc<Mutex<Clock>>,
    order: Arc<AtomicU8>,
    speaker: Option<Arc<Channel>>,
    mic: Option<Arc<Channel>>,
    thread: Option<JoinHandle<()>>,
}

impl Tape {
    /// `done` hears about the end, unless the recording was discarded.
    pub fn start(job: Job, done: impl FnOnce(Outcome) + Send + 'static) -> Tape {
        let clock = Arc::new(Mutex::new(Clock::new(sys::ticks())));
        let order = Arc::new(AtomicU8::new(RUN));
        let channel = |on: bool| (on && job.options.has_sound()).then(Arc::<Channel>::default);
        let (speaker, mic) = (channel(job.options.speaker), channel(job.options.mic));
        let mut tape = Tape { clock: clock.clone(), order: order.clone(), speaker: speaker.clone(), mic: mic.clone(), thread: None };
        tape.thread = Some(std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                // Otherwise Windows wakes us up to 15 ms late.
                timeBeginPeriod(1);
            }
            let r = record(&job, &clock, &order, speaker, mic);
            unsafe { timeEndPeriod(1) };
            eprintln!("DEBUG recorded {r:?} order {}", order.load(Ordering::Relaxed));
            if order.load(Ordering::Relaxed) != DISCARD {
                done(r);
            }
        }));
        tape
    }

    pub fn paused(&self) -> bool {
        self.clock.lock().unwrap().paused()
    }

    pub fn pause(&self, on: bool) {
        self.clock.lock().unwrap().set_paused(sys::ticks(), on);
    }

    pub fn elapsed(&self) -> i64 {
        self.clock.lock().unwrap().elapsed(sys::ticks())
    }

    pub fn stop(&self, save: bool) {
        self.pause(true);
        self.order.store(if save { SAVE } else { DISCARD }, Ordering::Relaxed);
    }

    /// Waits until the file is complete.
    pub fn join(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    pub fn speaker_broken(&self) -> bool {
        self.speaker.as_ref().is_some_and(|c| c.broken.load(Ordering::Relaxed))
    }

    pub fn mic_broken(&self) -> bool {
        self.mic.as_ref().is_some_and(|c| c.broken.load(Ordering::Relaxed))
    }
}

fn record(job: &Job, clock: &Arc<Mutex<Clock>>, order: &AtomicU8, speaker: Option<Arc<Channel>>, mic: Option<Arc<Channel>>) -> Outcome {
    let temporary = temporary_folder();
    std::fs::create_dir_all(&temporary).map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let mut listeners = Vec::new();
    let sources = [(&speaker, Source::Speaker), (&mic, Source::Mic(job.options.mic_id.clone()))];
    for (channel, source) in sources {
        if let Some(c) = channel {
            listeners.push(sound::listen(source, clock.clone(), c.clone(), stop.clone()));
        }
    }
    let channels: Vec<Arc<Channel>> = [speaker, mic].into_iter().flatten().collect();
    let written = write(job, &temporary, clock, order, &channels);
    stop.store(true, Ordering::Relaxed);
    for l in listeners {
        let _ = l.join();
    }
    let result = written.and_then(|file| {
        if order.load(Ordering::Relaxed) == DISCARD {
            return Err(String::new());
        }
        sys::save_recording(&job.folder, &file, job.stamp, job.options.format.extension())
    });
    let _ = std::fs::remove_dir_all(&temporary);
    result
}

fn temporary_folder() -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("SnapClip-{}-{n}", std::process::id()))
}

enum Target {
    Mp4 { file: Mp4, sound_from: i64 },
    Gif { path: PathBuf, file: Gif<BufWriter<File>>, size: (u32, u32) },
}

fn write(job: &Job, folder: &Path, clock: &Mutex<Clock>, order: &AtomicU8, channels: &[Arc<Channel>]) -> Outcome {
    let (w, h) = ((job.area.right - job.area.left) as u32, (job.area.bottom - job.area.top) as u32);
    let o = &job.options;
    let failed = |e: windows::core::Error| e.message();
    let mut grab = Grab::new(job.area, job.scale, o.pointer, o.clicks)
        .ok_or_else(|| tr("屏幕画面读取失败", "The screen couldn't be read").to_string())?;
    let open = |hardware| Mp4::new(folder, w, h, !channels.is_empty(), hardware).map(|file| Target::Mp4 { file, sound_from: 0 });
    let mut out = match o.format {
        Format::Mp4 => open(true).map_err(failed)?,
        Format::Gif => {
            let size = gif_size(w, h, job.scale);
            let path = folder.join("0.gif");
            let file = File::create(&path).and_then(|f| Gif::new(BufWriter::new(f), size.0 as u16, size.1 as u16));
            Target::Gif { path, file: file.map_err(|e| e.to_string())?, size }
        }
    };
    let long = match o.format {
        Format::Mp4 => SECOND / FPS as i64,
        Format::Gif => SECOND * GIF_DELAY as i64 / 100,
    };
    // Preparing takes a moment that should not be part of the recording.
    if !clock.lock().unwrap().paused() {
        *clock.lock().unwrap() = Clock::new(sys::ticks());
    }

    let mut next = 0;
    let mut trial = true;
    loop {
        let ended = order.load(Ordering::Relaxed);
        if ended == DISCARD {
            return Err(String::new());
        }
        let now = clock.lock().unwrap().elapsed(sys::ticks());
        // One picture at least, however short the recording was.
        if ended == SAVE && next > 0 {
            break;
        }
        if now < next * long {
            std::thread::sleep(Duration::from_millis(if clock.lock().unwrap().paused() { 15 } else { 2 }));
            continue;
        }
        let n = (now / long).max(next);
        let missed = n - next;
        let t0 = sys::ticks();
        let (px, changed) = grab.take();
        let took = (sys::ticks() - t0) * 1000 / SECOND;
        if next == 0 || took > 300 || ended == SAVE {
            eprintln!("DEBUG frame {next} n {n} took {took} ms ended {ended}");
        }
        let step = match &mut out {
            Target::Mp4 { file, sound_from } => {
                // The first picture stands for the time before it too.
                let first = next == 0;
                let from = if first { 0 } else { n };
                file.picture((changed || first).then_some(px), from * long, (n + 1 - from) * long)
                    .and_then(|_| add_sound(file, sound_from, channels, now - LATE))
                    .map_err(failed)
            }
            Target::Gif { file, size, .. } => {
                file.hold(missed as u32 * GIF_DELAY);
                if changed {
                    file.frame(&shrink(px, w, h, *size), GIF_DELAY).map_err(|e| e.to_string())
                } else {
                    file.hold(GIF_DELAY);
                    Ok(())
                }
            }
        };
        next = n + 1;
        match step {
            Ok(()) => {}
            // Start over with the encoder of Windows.
            Err(_) if trial && next < TRIAL && matches!(out, Target::Mp4 { .. }) => {
                drop(out);
                out = open(false).map_err(failed)?;
                trial = false;
                next = 0;
            }
            // The disk may be full. Save what there is.
            Err(e) => {
                order.store(SAVE, Ordering::Relaxed);
                return finish(out).map_err(|_| e);
            }
        }
    }
    if let Target::Mp4 { file, sound_from } = &mut out {
        if !channels.is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = add_sound(file, sound_from, channels, next * long);
    }
    finish(out)
}

fn finish(out: Target) -> Outcome {
    match out {
        Target::Mp4 { file, .. } => file.finish().map_err(|e| e.message()),
        Target::Gif { path, file, .. } => file.finish().map(|_| path).map_err(|e| e.to_string()),
    }
}

/// Writes the sound up to `to`, silence included.
fn add_sound(file: &mut Mp4, from: &mut i64, channels: &[Arc<Channel>], to: i64) -> windows::core::Result<()> {
    let to = to * RATE / SECOND;
    if channels.is_empty() || to - *from < 1024 {
        return Ok(());
    }
    let mut tracks: Vec<_> = channels.iter().map(|c| c.track.lock().unwrap()).collect();
    let mut tracks: Vec<&mut Track> = tracks.iter_mut().map(|t| &mut **t).collect();
    let samples = mix(&mut tracks, *from, to);
    file.sound(*from, &samples)?;
    *from = to;
    Ok(())
}

/// For the message after a failure.
pub fn explain(e: &str) -> String {
    trf!("录屏失败：{e}", "The recording failed: {e}")
}
