//! Offline text recognition with the engine built into Windows.

use crate::core::geom::*;
use crate::core::image::Image;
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
pub fn recognize(img: &Image) -> std::result::Result<Vec<Word>, String> {
    let engine = engine().ok_or("系统没有安装 OCR 语言包，请在 Windows 设置的“语言”里为中文添加“光学字符识别”。")?;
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
    let words = order_lines(run().map_err(|e| format!("识别失败：{}", e.message()))?);
    if words.is_empty() {
        return Err("未识别到文字".into());
    }
    Ok(words)
}
