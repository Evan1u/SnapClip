//! Checks that need real Win32 components.
#![cfg(windows)]

use snapclip::core::editor::*;
use snapclip::core::geom::*;
use snapclip::core::image::Image;
use snapclip::core::{ocr, qr};
use snapclip::win::gfx::Gfx;
use snapclip::win::sys;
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
