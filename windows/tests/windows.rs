//! Checks that need real Win32 components.
#![cfg(windows)]

use snapclip::core::editor::*;
use snapclip::core::geom::*;
use snapclip::core::image::Image;
use snapclip::core::{ocr, qr};
use snapclip::win::gfx::Gfx;
use snapclip::core::record::{Format, Options};
use snapclip::win::grab::Grab;
use snapclip::win::tape::{Job, Tape};
use snapclip::win::{media, sound, sys};
use windows::Win32::System::Com::*;

fn gfx() -> Gfx {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    Gfx::new().unwrap()
}

fn gradient(w: u32, h: u32) -> Image {
    let px = (0..h).flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, 200, 255]));
    Image::from_vec(w, h, px.collect())
}

fn note(kind: Kind, color: u32, width: f32) -> Annotation {
    Annotation { id: 1, kind, color: Color(color), width }
}

#[test]
fn export_without_notes_is_the_exact_crop() {
    let src = gradient(200, 150);
    let out = gfx().export(&src, r(20.0, 30.0, 100.0, 80.0), &[]).unwrap();
    assert!(out == src.crop(20, 30, 100, 80));
}

#[test]
fn blackout_leaves_nothing_and_touches_nothing_else() {
    let src = gradient(200, 150);
    let points = vec![p(50.0, 60.0), p(120.0, 60.0)];
    let a = note(Kind::Mosaic { points, mode: MosaicMode::Blackout }, 0, 24.0);
    let out = gfx().export(&src, r(10.0, 10.0, 180.0, 130.0), &[a]).unwrap();
    // Square tips: covered x 38..132, y 48..72 in source coordinates.
    for y in 10..140u32 {
        for x in 10..190u32 {
            let got = out.pixel(x - 10, y - 10);
            if (38..132).contains(&x) && (48..72).contains(&y) {
                assert_eq!(got, [0, 0, 0, 255], "leak at {x},{y}");
            } else if !(37..133).contains(&x) || !(47..73).contains(&y) {
                assert_eq!(got, src.pixel(x, y), "stray ink at {x},{y}");
            }
        }
    }
}

#[test]
fn diagonal_blackout_covers_every_square_the_cursor_showed() {
    let src = gradient(200, 200);
    for (a, b) in [(p(40.0, 40.0), p(150.0, 120.0)), (p(40.0, 150.0), p(150.0, 60.0)), (p(150.0, 60.0), p(40.0, 150.0))] {
        let kind = Kind::Mosaic { points: vec![a, b, p(100.0, 160.0)], mode: MosaicMode::Blackout };
        let out = gfx().export(&src, r(0.0, 0.0, 200.0, 200.0), &[note(kind, 0, 24.0)]).unwrap();
        for i in 0..=20 {
            let f = i as f32 / 20.0;
            let c = p(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f);
            for (dx, dy) in [(-11.0, -11.0), (10.0, -11.0), (-11.0, 10.0), (10.0, 10.0), (0.0, 0.0)] {
                let q = c.offset(dx, dy);
                assert_eq!(out.pixel(q.x as u32, q.y as u32), [0, 0, 0, 255], "leak at {q:?}");
            }
        }
    }
}

#[test]
fn single_click_blackout_is_a_square() {
    let a = note(Kind::Mosaic { points: vec![p(50.0, 50.0)], mode: MosaicMode::Blackout }, 0, 24.0);
    let out = gfx().export(&gradient(100, 100), r(0.0, 0.0, 100.0, 100.0), &[a]).unwrap();
    assert_eq!(out.pixel(39, 39), [0, 0, 0, 255]);
    assert_eq!(out.pixel(61, 61), [0, 0, 0, 255]);
    assert_eq!(out.pixel(36, 50)[2], 200);
}

#[test]
fn pixelation_and_shapes_are_drawn() {
    let src = gradient(200, 150);
    let mosaic = note(Kind::Mosaic { points: vec![p(40.0, 40.0), p(80.0, 40.0)], mode: MosaicMode::Pixelate }, 0, 24.0);
    let rect = note(Kind::Rect(r(100.0, 80.0, 60.0, 40.0)), 0x34A853, 4.0);
    let arrow = note(Kind::Arrow(p(20.0, 120.0), p(90.0, 120.0)), 0xE96548, 4.0);
    let out = gfx().export(&src, r(0.0, 0.0, 200.0, 150.0), &[rect, arrow, mosaic]).unwrap();
    assert_eq!(out.pixel(49, 37), src.blocks(12).pixel(4, 3));
    assert_eq!(out.pixel(130, 80), [0x53, 0xA8, 0x34, 255]);
    assert_eq!(out.pixel(130, 100), src.pixel(130, 100));
    assert_eq!(out.pixel(40, 120), [0x48, 0x65, 0xE9, 255]);
}

fn spot(area: R, shape: Shape) -> Annotation {
    note(Kind::Spot { area, shape, dim: 0.75 }, 0, 12.0)
}

#[test]
fn highlights_darken_everything_else() {
    let src = Image::from_vec(300, 200, vec![200; 300 * 200 * 4]);
    let notes = [
        note(Kind::Pen(vec![p(20.0, 180.0), p(150.0, 180.0), p(280.0, 180.0)]), 0xE96548, 6.0),
        spot(r(20.0, 20.0, 70.0, 80.0), Shape::Rect),
        spot(r(100.0, 40.0, 80.0, 80.0), Shape::Rounded),
        spot(r(200.0, 40.0, 80.0, 80.0), Shape::Ellipse),
        note(Kind::Mosaic { points: vec![p(50.0, 50.0)], mode: MosaicMode::Blackout }, 0, 10.0),
    ];
    let out = gfx().export(&src, r(0.0, 0.0, 300.0, 200.0), &notes).unwrap();
    let grey = |x: u32, y: u32| out.pixel(x, y)[0];
    for (x, y) in [(21, 21), (88, 98), (110, 60), (140, 41), (240, 80), (240, 42)] {
        assert_eq!(grey(x, y), 200, "bright at {x},{y}");
    }
    // Outside, between, and in the corners that the shapes leave out.
    for (x, y) in [(5, 5), (95, 80), (100, 40), (179, 119), (210, 48), (150, 150)] {
        assert!(grey(x, y).abs_diff(50) <= 1, "dark at {x},{y}: {}", grey(x, y));
    }
    assert_eq!(grey(50, 50), 0, "redactions stay below");
    assert_eq!(out.pixel(150, 180), [0x48, 0x65, 0xE9, 255], "the pen is not darkened");
}

/// Wine cannot combine shapes.
#[test]
#[ignore = "needs real Windows"]
fn overlapping_highlights_are_one_bright_area() {
    let src = Image::from_vec(300, 200, vec![200; 300 * 200 * 4]);
    let notes = [
        spot(r(20.0, 20.0, 100.0, 80.0), Shape::Rect),
        spot(r(80.0, 40.0, 100.0, 80.0), Shape::Rounded),
        spot(r(150.0, 60.0, 100.0, 100.0), Shape::Ellipse),
    ];
    let out = gfx().export(&src, r(0.0, 0.0, 300.0, 200.0), &notes).unwrap();
    for (x, y) in [(21, 21), (100, 60), (118, 90), (140, 80), (165, 100), (200, 110)] {
        assert_eq!(out.pixel(x, y)[0], 200, "bright at {x},{y}");
    }
    for (x, y) in [(5, 5), (130, 30), (81, 119), (247, 63), (280, 100)] {
        assert!(out.pixel(x, y)[0].abs_diff(50) <= 1, "dark at {x},{y}: {:?}", out.pixel(x, y));
    }
}

#[test]
fn steps_have_a_centred_number_and_an_arrow() {
    let white = Image::from_vec(400, 200, vec![255; 400 * 200 * 4]);
    let at = |i: u32| p(50.0 + 100.0 * i as f32, 60.0);
    let step = |i: u32, number: u32, tip: Option<P>| {
        note(Kind::Step { number, at: at(i), radius: 30.0, tip }, 0xE96548, 4.0)
    };
    let notes = [step(0, 1, None), step(1, 8, None), step(2, 28, Some(p(250.0, 180.0))), step(3, 888, None)];
    // Exported from a crop, so that positions have to be shifted.
    let out = gfx().export(&white, r(10.0, 20.0, 380.0, 180.0), &notes).unwrap();
    if let Ok(dir) = std::env::var("SNAPCLIP_SHOTS") {
        std::fs::write(std::path::Path::new(&dir).join("steps.png"), out.to_png().unwrap()).unwrap();
    }
    let coral = [0x48, 0x65, 0xE9, 255];
    for i in 0..4 {
        let c = at(i).offset(-10.0, -20.0);
        assert_eq!(out.pixel(c.x as u32, c.y as u32 - 27), coral, "disc {i}");
        assert_eq!(out.pixel(c.x as u32, c.y as u32 - 33), [255; 4], "outside {i}");
        // The number is white, stays well inside and is in the middle.
        let ink = |x: i32, y: i32| out.pixel((c.x as i32 + x) as u32, (c.y as i32 + y) as u32)[0] > 200;
        let dots: Vec<(i32, i32)> =
            (-29..29).flat_map(|y| (-29..29).map(move |x| (x, y))).filter(|(x, y)| x * x + y * y < 28 * 28 && ink(*x, *y)).collect();
        let span = |v: Vec<i32>| (*v.iter().min().unwrap(), *v.iter().max().unwrap());
        for (lo, hi) in [span(dots.iter().map(|d| d.0).collect()), span(dots.iter().map(|d| d.1).collect())] {
            assert!((lo + hi + 1).abs() <= 3 && hi < 26, "number {i}: {lo}..{hi}");
        }
    }
    assert_eq!(out.pixel(240, 110), coral, "arrow");
    assert_eq!(out.pixel(240, 150), coral, "arrow head");
}

#[test]
fn text_is_drawn_inside_its_measured_box() {
    let g = gfx();
    let white = Image::from_vec(400, 200, vec![255; 400 * 200 * 4]);
    let text = "截图 SnapClip\n第二行";
    let (w, h) = g.measure_note(text, Font::System, 24.0);
    assert!(w > 100.0 && w < 260.0 && h > 60.0 && h < 70.0, "{w}x{h}");
    let frame = r(50.0, 50.0, w, h);
    let kind = Kind::Text { text: text.into(), frame, font: Font::System, size: 24.0, angle: 0.0 };
    let out = g.export(&white, r(0.0, 0.0, 400.0, 200.0), &[note(kind, 0, 0.0)]).unwrap();
    let mut ink = 0;
    for y in 0..200 {
        for x in 0..400 {
            if out.pixel(x, y)[0] < 128 {
                ink += 1;
                assert!(frame.inset(-3.0).contains(p(x as f32, y as f32)), "ink outside at {x},{y}");
            }
        }
    }
    assert!(ink > 300, "{ink}");
}

#[test]
fn dib_is_bottom_up_with_a_valid_header() {
    let img = gradient(10, 5);
    let dib = sys::to_dib(&img);
    assert_eq!(dib.len(), 40 + 10 * 5 * 4);
    assert_eq!(dib[0..4], 40u32.to_le_bytes());
    assert_eq!(dib[40..44], img.pixel(0, 4));
}

#[test]
fn saving_never_overwrites() {
    let dir = std::env::temp_dir().join(format!("snapclip-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stamp = sys::now();
    let a = sys::save_png(&dir, b"one", stamp).unwrap();
    let b = sys::save_png(&dir, b"two", stamp).unwrap();
    assert!(b.ends_with(" 2.png"), "{b}");
    assert_eq!(std::fs::read(dir.join(a)).unwrap(), b"one");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Rendered text and a QR code survive export and are recognized again.
/// OCR needs a Windows language pack, so it is skipped where none exists.
#[test]
fn ocr_reads_rendered_text() {
    let g = gfx();
    let white = Image::from_vec(700, 160, vec![255; 700 * 160 * 4]);
    let text = "SnapClip reads this line";
    let (w, h) = g.measure_note(text, Font::System, 28.0);
    let kind = Kind::Text { text: text.into(), frame: r(30.0, 40.0, w, h), font: Font::System, size: 28.0, angle: 0.0 };
    let img = g.export(&white, r(0.0, 0.0, 700.0, 160.0), &[note(kind, 0, 0.0)]).unwrap();
    match snapclip::win::ocr::recognize(&img) {
        Ok(words) => {
            assert_eq!(ocr::join(&words), text);
            assert!(words[0].rect.x > 20.0 && words[0].rect.x < 45.0, "{:?}", words[0]);
        }
        Err(e) if e.contains("语言包") => eprintln!("SKIPPED: {e}"),
        Err(e) => panic!("{e}"),
    }
    assert!(qr::detect(&img).is_empty());
}

mod updating {
    use snapclip::core::update::Release;
    use snapclip::win::update::*;
    use std::path::PathBuf;
    use std::process::Command;

    const EXE: &str = env!("CARGO_BIN_EXE_SnapClip");

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("snapclip-update-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn release(version: &str, data: &[u8]) -> Release {
        Release { version: version.into(), url: String::new(), sha256: sha256(data).unwrap() }
    }

    #[test]
    fn sha256_matches_the_standard_vector() {
        let hex: String = sha256(b"abc").unwrap().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    /// Needs the network: `cargo test --test windows -- --ignored`.
    #[test]
    #[ignore]
    fn reads_the_real_release_list() {
        match check() {
            Ok(found) => println!("newer release: {found:?}"),
            // Shared CI addresses run into GitHub's anonymous rate limit.
            Err(e) => assert!(e.contains("403") || e.contains("429"), "{e}"),
        }
    }

    #[test]
    fn replaces_an_executable_that_is_running() {
        let dir = folder("swap");
        let exe = dir.join("SnapClip.exe");
        std::fs::copy(EXE, &exe).unwrap();
        // Waits for this test process, and so keeps the file in use.
        let pid = std::process::id().to_string();
        let mut running = Command::new(&exe).args(["--background", "--after-update", &pid]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));

        let mut data = std::fs::read(EXE).unwrap();
        data.extend_from_slice(b"new build");
        let staged = stage(&exe, &data, &release(VERSION, &data)).unwrap();
        let swapped = swap(&exe, &staged);
        let _ = running.kill();
        let _ = running.wait();
        swapped.unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), data);
        assert!(!staged.exists());
        assert!(dir.join("SnapClip.old.exe").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_damaged_or_mislabelled_builds() {
        let dir = folder("reject");
        let exe = dir.join("SnapClip.exe");
        let data = std::fs::read(EXE).unwrap();
        let good = release(VERSION, &data);
        assert!(stage(&exe, &data[1..], &good).unwrap_err().contains("校验失败"));
        assert!(stage(&exe, &data, &release("99.0.0", &data)).unwrap_err().contains("版本不符"));
        assert!(stage(&exe, b"not a program", &release(VERSION, b"not a program")).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

// MARK: recordings

/// Values from an MP4 file: length in seconds, pictures, and whether it has sound.
fn mp4(data: &[u8]) -> (f64, u32, bool) {
    let find = |name: &[u8]| data.windows(4).position(|w| w == name);
    let number = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
    let head = find(b"mvhd").expect("no index in the file") + 4;
    let long = data[head] == 1;
    let (scale, length) = if long { (number(head + 20), number(head + 28)) } else { (number(head + 12), number(head + 16)) };
    // The picture track comes first.
    let sizes = find(b"stsz").unwrap() + 4;
    (length as f64 / scale as f64, number(sizes + 8), find(b"mp4a").is_some())
}

fn record(options: Options, seconds: f32, pause: bool) -> std::result::Result<Vec<u8>, String> {
    gfx();
    let folder = std::env::temp_dir().join(format!("snapclip-test-{:?}", options.format));
    std::fs::create_dir_all(&folder).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let area = windows::Win32::Foundation::RECT { left: 100, top: 100, right: 501, bottom: 401 };
    let job = Job { area, scale: 1.0, options, stamp: sys::now(), folder };
    let sleep = |s: f32| std::thread::sleep(std::time::Duration::from_secs_f32(s));
    let mut tape = Tape::start(job, move |r| tx.send(r).unwrap());
    // How long the encoder needs to start differs a lot between computers.
    // After 20 s, `recv` below tells what went wrong.
    for _ in 0..1000 {
        if tape.elapsed() > 0 {
            break;
        }
        sleep(0.02);
    }
    sleep(seconds / 2.0);
    if pause {
        tape.pause(true);
        sleep(1.0);
        tape.pause(false);
    }
    sleep(seconds / 2.0);
    println!("speaker broken: {}, microphone broken: {}", tape.speaker_broken(), tape.mic_broken());
    tape.stop(true);
    tape.join();
    let path = rx.recv().unwrap()?;
    let data = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    Ok(data)
}

#[test]
fn records_a_video() {
    let data = record(Options::default(), 3.0, true).unwrap();
    let (length, pictures, sound) = mp4(&data);
    println!("{} bytes, {length:.2} s, {pictures} pictures, sound {sound}", data.len());
    assert!((2.6..3.7).contains(&length), "the pause is left out");
    assert!(pictures as f64 > length * 20.0);
    assert!(sound);
}

#[test]
fn records_a_gif() {
    let o = Options { format: Format::Gif, clicks: true, ..Default::default() };
    let data = record(o, 1.0, false).unwrap();
    println!("{} bytes", data.len());
    assert_eq!(&data[..6], b"GIF89a");
    assert_eq!(u16::from_le_bytes([data[6], data[7]]), 401);
    assert_eq!(data.last(), Some(&0x3B));
}

#[test]
fn a_discarded_recording_leaves_nothing() {
    gfx();
    let folder = std::env::temp_dir().join("snapclip-test-discard");
    std::fs::create_dir_all(&folder).unwrap();
    let area = windows::Win32::Foundation::RECT { left: 0, top: 0, right: 100, bottom: 100 };
    let options = Options { format: Format::Gif, ..Default::default() };
    let job = Job { area, scale: 1.0, options, stamp: sys::now(), folder: folder.clone() };
    let mut tape = Tape::start(job, |_| panic!("nobody wants to hear about it"));
    std::thread::sleep(std::time::Duration::from_millis(300));
    tape.stop(false);
    tape.join();
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
}

#[test]
fn how_fast_the_screen_is_read() {
    let area = windows::Win32::Foundation::RECT { left: 0, top: 0, right: 640, bottom: 480 };
    let mut grab = Grab::new(area, 1.0, true, true).unwrap();
    let t = std::time::Instant::now();
    for _ in 0..20 {
        assert_eq!(grab.take().0.len(), 640 * 480 * 4);
    }
    println!("graphics card: {}, {} us per picture", grab.is_fast(), t.elapsed().as_micros() / 20);
    println!("cameras: {:?}, microphones: {:?}", media::cameras(), sound::microphones());
}
