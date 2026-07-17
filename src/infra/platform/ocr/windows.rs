//! Windows 平台：调用系统内置 OCR 引擎（Windows.Media.Ocr）。

use futures::executor::block_on;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::{OcrEngine, OcrResult};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

use super::OcrLine;

/// 解码 PNG 字节并调用 OCR 识别，返回原始结果。
fn decode_and_recognize(png_bytes: &[u8]) -> Result<OcrResult, String> {
    if png_bytes.is_empty() {
        return Err("PNG 数据为空".into());
    }

    // WinRT 需要 COM 初始化；若已初始化则 S_FALSE 也是 Ok，忽略即可。
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| format!("创建内存流失败: {e}"))?;

    let writer = DataWriter::CreateDataWriter(&stream)
        .map_err(|e| format!("创建 DataWriter 失败: {e}"))?;

    writer
        .WriteBytes(png_bytes)
        .map_err(|e| format!("写入 PNG 字节失败: {e}"))?;

    block_on(
        writer
            .StoreAsync()
            .map_err(|e| format!("StoreAsync 启动失败: {e}"))?
            .into_future(),
    )
    .map_err(|e| format!("StoreAsync 失败: {e}"))?;

    block_on(
        writer
            .FlushAsync()
            .map_err(|e| format!("FlushAsync 启动失败: {e}"))?
            .into_future(),
    )
    .map_err(|e| format!("FlushAsync 失败: {e}"))?;

    stream
        .Seek(0)
        .map_err(|e| format!("重置流位置失败: {e}"))?;

    let decoder = block_on(
        BitmapDecoder::CreateAsync(&stream)
            .map_err(|e| format!("启动图片解码失败: {e}"))?
            .into_future(),
    )
    .map_err(|e| format!("图片解码失败: {e}"))?;

    let bitmap = block_on(
        decoder
            .GetSoftwareBitmapAsync()
            .map_err(|e| format!("启动 GetSoftwareBitmap 失败: {e}"))?
            .into_future(),
    )
    .map_err(|e| format!("获取 SoftwareBitmap 失败: {e}"))?;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| format!("创建 OCR 引擎失败: {e}"))?;

    block_on(
        engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("启动 OCR 识别失败: {e}"))?
            .into_future(),
    )
    .map_err(|e| format!("OCR 识别失败: {e}"))
}

/// 从 PNG 字节中识别文字。
///
/// 实现步骤：
/// 1. 初始化 COM（STA；WinRT API 需要）。
/// 2. PNG 字节写入内存流。
/// 3. BitmapDecoder 解码为 SoftwareBitmap。
/// 4. OcrEngine 按用户首选语言识别。
/// 5. 返回 Lines 拼接后的文本。
pub fn recognize_text_from_png(png_bytes: &[u8]) -> Result<String, String> {
    let result = decode_and_recognize(png_bytes)?;
    let text = result.Text().map_err(|e| format!("读取识别结果失败: {e}"))?;
    Ok(text.to_string())
}

/// 从 PNG 字节中识别文字，返回每行的文本与包围盒。
pub fn recognize_lines_from_png(png_bytes: &[u8]) -> Result<Vec<OcrLine>, String> {
    let result = decode_and_recognize(png_bytes)?;

    let lines = result
        .Lines()
        .map_err(|e| format!("读取 OCR 行列表失败: {e}"))?;

    let mut out = Vec::new();
    for line in lines {
        let text = line.Text().map_err(|e| format!("读取行文本失败: {e}"))?;
        let words = line.Words().map_err(|e| format!("读取行内单词失败: {e}"))?;

        // 行没有直接坐标，取所有 Word 包围盒的并集
        let mut min_x = f64::MAX;
        let mut min_y = f64::MAX;
        let mut max_x = f64::MIN;
        let mut max_y = f64::MIN;
        let mut has_word = false;
        for word in words {
            let rect = word.BoundingRect().map_err(|e| format!("读取单词坐标失败: {e}"))?;
            let x = rect.X as f64;
            let y = rect.Y as f64;
            let r = x + rect.Width as f64;
            let b = y + rect.Height as f64;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(r);
            max_y = max_y.max(b);
            has_word = true;
        }

        if has_word {
            out.push(OcrLine {
                text: text.to_string(),
                x: min_x,
                y: min_y,
                w: max_x - min_x,
                h: max_y - min_y,
            });
        } else {
            out.push(OcrLine {
                text: text.to_string(),
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            });
        }
    }

    Ok(out)
}
