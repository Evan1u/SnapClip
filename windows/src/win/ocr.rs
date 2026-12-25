//! Offline text recognition with the engine built into Windows.

use crate::core::geom::*;
use crate::core::image::Image;
use crate::core::lang::tr;
use crate::trf;
use crate::core::ocr::{order_lines, Word};
use windows::core::*;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

fn engine() -> Option<OcrEngine> {
    // The Chinese engines also read English, so prefer them.
    for tag in [h!("zh-Hans-CN"), h!("zh-Hant-TW")] {
        if let Ok(e) = Language::CreateLanguage(tag).and_then(|l| OcrEngine::TryCreateFromLanguage(&l)) {
            return Some(e);
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(h!("en-US"))?))
        .ok()
}

/// Blocking; call from a worker thread. Rectangles are in image pixels.
///
/// Long screenshots go through in overlapping bands, since the engine limits
/// the image size and would otherwise get an unreadably small copy.
pub fn recognize(img: &Image) -> std::result::Result<Vec<Word>, String> {
    const BAND: u32 = 2000;
    const OVERLAP: u32 = 80;
    let mut lines = Vec::new();
    let mut y = 0;
    while y < img.h {
        // A short rest joins the last band.
        let end = if img.h - y < BAND * 3 / 2 { img.h } else { y + BAND };
        let (from, to) = (y.saturating_sub(OVERLAP), (end + OVERLAP).min(img.h));
        let part = if to - from == img.h { img.clone() } else { img.crop(0, from, img.w, to - from) };
        for mut line in read(&part)? {
            line.iter_mut().for_each(|w| w.rect.y += from as f32);
            // Lines in an overlap are seen twice; one band owns each of them.
            let c = line.iter().map(|w| w.rect.center().y).sum::<f32>() / line.len().max(1) as f32;
            if c >= y as f32 && c < end as f32 {
                lines.push(line);
            }
        }
        y = end;
    }
    let words = order_lines(lines);
    if words.is_empty() {
        return Err(tr("未识别到文字", "No text found").into());
    }
    Ok(words)
}

fn read(img: &Image) -> std::result::Result<Vec<Vec<Word>>, String> {
    let engine = engine().ok_or(tr("系统没有安装 OCR 语言包，请在 Windows 设置的“语言”里为中文添加“光学字符识别”。", "Windows has no OCR language installed. Open Language in Windows Settings and add optical character recognition."))?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(4096);
    // The engine misses text below roughly 15 px, common at 100% scaling.
    let input = if img.w.max(img.h) * 2 <= max.min(5200) {
        img.doubled()
    } else {
        img.thumbnail(max, max)
    };
    let f = img.w as f32 / input.w as f32;
    let run = || -> Result<Vec<Vec<Word>>> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(&input.bgra)?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            input.w as i32,
            input.h as i32,
        )?;
        let result = engine.RecognizeAsync(&bmp)?.join()?;
        let mut lines = Vec::new();
        for line in result.Lines()? {
            let mut words = Vec::new();
            for w in line.Words()? {
                let b = w.BoundingRect()?;
                words.push(Word {
                    text: w.Text()?.to_string(),
                    rect: r(b.X * f, b.Y * f, b.Width * f, b.Height * f),
                    line: 0,
                });
            }
            lines.push(words);
        }
        Ok(lines)
    };
    run().map_err(|e| trf!("识别失败：{}", "Text recognition failed: {}", e.message()))
}
