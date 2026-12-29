//! 截图用系统自带的 screencapture，文字识别用系统的 Vision，都不需要联网。

use std::path::Path;
use std::process::Command;

use anyhow::Context;
use core_graphics::access::ScreenCaptureAccess;
use objc2::rc::autoreleasepool;
use objc2::runtime::NSObjectProtocol;
use objc2::{sel, AnyThread};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use crate::core::geometry::Rect;
use crate::core::paragraph::TextLine;
use crate::core::png;

/// 想识别的语言，排在前面的优先。老系统不支持其中一部分，用之前先过滤。
const LANGUAGES: [&str; 5] = ["zh-Hans", "en-US", "ja-JP", "ko-KR", "zh-Hant"];

pub fn ensure_access() -> bool {
    let access = ScreenCaptureAccess::default();
    // request 只在用户从没做过选择时弹系统窗口，之后直接返回结果
    access.preflight() || access.request()
}

pub fn open_access_settings() {
    let url = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
    if let Err(err) = Command::new("/usr/bin/open").arg(url).status() {
        log::error!("open screen access settings failed: {err}");
    }
}

/// 多屏、缩放、按空格选窗口、esc 取消都由系统处理。
pub fn capture_region(path: &Path) -> anyhow::Result<bool> {
    Command::new("/usr/sbin/screencapture")
        .args(["-i", "-x", "-t", "png"])
        .arg(path)
        .status()
        .context("无法启动系统截图")?;
    // 取消时不会生成文件
    Ok(path.exists())
}

pub fn recognize_text(path: &Path) -> anyhow::Result<Vec<TextLine>> {
    let (width, height) = png::size(&std::fs::read(path)?).context("无法读取图片")?;
    let (width, height) = (f64::from(width), f64::from(height));

    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        request.setRecognitionLanguages(&supported_languages(&request));
        // macOS 13+
        if request.respondsToSelector(sel!(setAutomaticallyDetectsLanguage:)) {
            request.setAutomaticallyDetectsLanguage(true);
        }

        // SAFETY: 不传任何选项，字典类型不会出错
        let handler = unsafe {
            VNImageRequestHandler::initWithURL_options(
                VNImageRequestHandler::alloc(),
                &url,
                &NSDictionary::new(),
            )
        };
        let base: &VNRequest = &request;
        handler
            .performRequests_error(&NSArray::from_slice(&[base]))
            .map_err(|err| anyhow::anyhow!("文字识别失败：{}", err.localizedDescription()))?;

        let lines = request
            .results()
            .map(|results| results.to_vec())
            .unwrap_or_default()
            .iter()
            .filter_map(|line| {
                let text = line.topCandidates(1).firstObject()?.string().to_string();
                // 归一化坐标，原点在左下角
                let b = unsafe { line.boundingBox() };
                Some(TextLine {
                    text,
                    rect: Rect {
                        x: b.origin.x * width,
                        y: (1.0 - b.origin.y - b.size.height) * height,
                        width: b.size.width * width,
                        height: b.size.height * height,
                    },
                })
            })
            .collect();
        Ok(lines)
    })
}

#[allow(deprecated)] // 新接口要 macOS 12，这个从 11 起就有
fn supported_languages(request: &VNRecognizeTextRequest) -> objc2::rc::Retained<NSArray<NSString>> {
    // SAFETY: 只读查询，参数都来自系统自己给的值
    let supported = unsafe {
        VNRecognizeTextRequest::supportedRecognitionLanguagesForTextRecognitionLevel_revision_error(
            VNRequestTextRecognitionLevel::Accurate,
            request.revision(),
        )
    };
    let supported: Vec<String> = supported
        .map(|list| list.to_vec().iter().map(|s| s.to_string()).collect())
        .unwrap_or_default();
    let wanted: Vec<_> = LANGUAGES
        .iter()
        .filter(|l| supported.iter().any(|s| s == *l))
        .map(|l| NSString::from_str(l))
        .collect();
    NSArray::from_retained_slice(&wanted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paragraph;

    fn recognize(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        paragraph::merge(recognize_text(&path).unwrap())
    }

    #[test]
    fn recognizes_english_paragraphs() {
        let text = recognize("en.png");
        assert!(
            text.starts_with("Memory Management\nSwift uses Automatic"),
            "{text}"
        );
        assert!(
            text.contains("manage your app's memory usage. In most"),
            "{text}"
        );
        assert_eq!(text.lines().count(), 4, "{text}");
    }

    #[test]
    fn recognizes_chinese_paragraphs() {
        let text = recognize("zh.png");
        assert!(text.contains("请大家提前十分钟到场"), "{text}");
        assert_eq!(text.lines().count(), 2, "{text}");
    }
}
