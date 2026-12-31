//! The host sets plain text with CoreText and measures it with a `UILabel`. The two have to end their lines at the same words.

use block2::RcBlock;
use objc2::{AnyThread, MainThreadMarker};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    NSTextAlignment, UIColor, UIFont, UIFontWeightBold, UIFontWeightRegular, UIGraphicsImageRenderer, UIGraphicsImageRendererContext, UILabel,
};
use scion_ios::capture::line_ends;

const TEXTS: [&str; 18] = [
    "Pick a feeling, not a pin",
    "Seven hills and a river that acts like a sea",
    "Noise, then a courtyard with no noise in it",
    "Prices from $1,285.00 of $2,400.00 a night, tax not included",
    "It has stood at the edge of the Tagus since the 1510s, carved all over with ropes and knots. Ships left from here for places nobody had a map of.",
    "One\nTwo words here and a tail\nThree",
    "a-b-c well-known state-of-the-art mother-in-law tail",
    "Donaudampfschifffahrtsgesellschaft fährt heute nicht",
    "Zażółć gęślą jaźń, a potem jeszcze raz od początku",
    "Добро пожаловать в Лиссабон, город семи холмов и трамваев",
    "通知とプライバシーの設定を変更する",
    "東京 大阪 京都 と 奈良 を めぐる 旅",
    "更改通知和隐私设置以及提醒时间安排",
    "การตั้งค่าการแจ้งเตือนและความเป็นส่วนตัว",
    "ไปเที่ยว เชียงใหม่ กับ เพื่อน",
    "알림 및 개인정보 보호 설정을 변경합니다 그리고 저장합니다",
    "여행을 떠나기 전에 짐을 확인하세요",
    "السفر إلى لشبونة في الربيع مع الأصدقاء",
];
const WIDTHS: [f64; 4] = [140.0, 180.0, 260.0, 340.0];

/// What a label draws of `text`, in the room it asks for.
fn picture(text: &str, font: &UIFont, width: f64, mtm: MainThreadMarker) -> (f64, Vec<u8>) {
    let label = UILabel::new(mtm);
    label.setNumberOfLines(0);
    // SAFETY: a font and a colour, set on the main thread.
    unsafe {
        label.setFont(Some(font));
        label.setTextColor(Some(&UIColor::blackColor()));
    }
    label.setTextAlignment(NSTextAlignment::Left);
    label.setText(Some(&NSString::from_str(text)));
    let height = label.sizeThatFits(CGSize::new(width, 10_000.0)).height;
    let room = CGRect::new(CGPoint::ZERO, CGSize::new(width, height));
    label.setFrame(room);
    let renderer = UIGraphicsImageRenderer::initWithBounds(UIGraphicsImageRenderer::alloc(), room);
    let drawn = label;
    let draw = RcBlock::new(move |context: std::ptr::NonNull<UIGraphicsImageRendererContext>| {
        // SAFETY: the renderer passes a live context for the duration of the block.
        drawn.layer().renderInContext(&unsafe { context.as_ref() }.CGContext());
    });
    // SAFETY: the block runs before this returns and only draws.
    (height, unsafe { renderer.PNGDataWithActions(RcBlock::as_ptr(&draw)) }.to_vec())
}

/// `text` with a new paragraph wherever the host ends a line.
fn parted(text: &str, ends: &[usize]) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut start = 0;
    let lines: Vec<String> = ends
        .iter()
        .map(|&end| {
            let line = String::from_utf16(&units[start..end]).expect("a line ends between two letters");
            start = end;
            line.trim_end_matches('\n').to_string()
        })
        .collect();
    assert_eq!(start, units.len(), "every letter is on a line: {text}");
    lines.join("\n")
}

pub fn check() {
    let mtm = MainThreadMarker::new().expect("the main thread");
    let (mut compared, mut several, mut wrong) = (0, 0, Vec::new());
    for text in TEXTS {
        for width in WIDTHS {
            for (size, weight) in [(17.0, 400), (28.0, 700)] {
                // SAFETY: constants of UIKit.
                let font = UIFont::systemFontOfSize_weight(size, unsafe { if weight == 400 { UIFontWeightRegular } else { UIFontWeightBold } });
                let ends = line_ends(text, size, weight, width);
                compared += 1;
                several += usize::from(ends.len() > 1);
                if picture(text, &font, width, mtm) != picture(&parted(text, &ends), &font, width, mtm) {
                    wrong.push(format!("{size} in {width}: {:?}", parted(text, &ends)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {compared} texts end their lines elsewhere than a label:\n{}", wrong.len(), wrong.join("\n"));
    assert!(several > 60, "only {several} of {compared} have several lines");
    println!("{compared} texts end their lines where a label does, {several} of them with several lines");
}
