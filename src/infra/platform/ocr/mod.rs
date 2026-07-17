//! OCR 模块：调用 Windows 10/11 内置 OCR 引擎识别图片中的文字。
//!
//! 仅 Windows 平台可用，依赖 `Windows.Media.Ocr` WinRT API。
//! 若系统未安装 OCR 语言包，创建 OcrEngine 会失败，返回明确错误。

#[cfg(target_os = "windows")]
mod windows;

/// 识别到的文字行，包含文本与像素坐标。
#[derive(Debug, Clone)]
pub struct OcrLine {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 从 PNG 字节中识别文字，返回识别到的文本。
///
/// 文本按行拼接，行之间用 `\n` 分隔。无文字时返回空字符串。
#[cfg(target_os = "windows")]
pub fn recognize_text_from_png(png_bytes: &[u8]) -> Result<String, String> {
    windows::recognize_text_from_png(png_bytes)
}

/// 从 PNG 字节中识别文字，返回每行的文本与包围盒。
#[cfg(target_os = "windows")]
pub fn recognize_lines_from_png(png_bytes: &[u8]) -> Result<Vec<OcrLine>, String> {
    windows::recognize_lines_from_png(png_bytes)
}

/// 非 Windows 平台占位实现。
#[cfg(not(target_os = "windows"))]
pub fn recognize_text_from_png(_png_bytes: &[u8]) -> Result<String, String> {
    Err("OCR 仅支持 Windows 平台".into())
}

/// 非 Windows 平台占位实现。
#[cfg(not(target_os = "windows"))]
pub fn recognize_lines_from_png(_png_bytes: &[u8]) -> Result<Vec<OcrLine>, String> {
    Err("OCR 仅支持 Windows 平台".into())
}
