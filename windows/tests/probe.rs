#![cfg(windows)]
use snapclip::core::image::Image;
#[test]
fn probe() {
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
    for f in std::fs::read_dir("../fixtures/tables").unwrap() {
        let f = f.unwrap().path();
        if f.extension().is_none_or(|e| e != "png") { continue; }
        let img = Image::from_png(&std::fs::read(&f).unwrap()).unwrap();
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        match snapclip::win::ocr::recognize(&img) {
            Ok(ws) => {
                let v: Vec<_> = ws.iter().map(|w| serde_json::json!([w.text, w.rect.x.round(), w.rect.y.round(), w.rect.w.round(), w.rect.h.round(), w.line])).collect();
                println!("PROBE {name} {} {} {}", img.w, img.h, serde_json::Value::from(v));
            }
            Err(e) => println!("PROBE {name} error {e}"),
        }
    }
}
