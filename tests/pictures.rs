//! Real pictures through the real models (./fetch-models.sh).

use std::path::Path;

fn read(name: &str) -> Vec<String> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let p = image::open(here.join("tests/pictures").join(name)).unwrap().into_rgb8();
    splash_ocr::text_in(&p, &here.join("models")).unwrap().into_iter().map(|l| l.text).collect()
}

#[test]
fn a_screen() {
    let l = read("en.png");
    assert_eq!(l, ["The quick brown fox jumps over the lazy dog.", "Invoice 2026-0417, total: €1,284.50 (VAT 21%)", "https://github.com/MVDW-SplashOS/SplashOCR", "mail: someone@example.org"]);
    assert_eq!(read("dark.png")[0], "Dark theme text on black");
}

#[test]
fn small_letters() {
    assert_eq!(read("small.png"), ["The quick brown fox jumps over the lazy dog.", "Settings are stored in /var/home and survive a restart."]);
}

#[test]
fn slanted_and_turned() {
    assert_eq!(read("rot.png"), ["This line is slanted a little", "and so is this one"]);
    assert_eq!(read("rot90.png"), ["This text stands on its side"]);
    assert_eq!(read("rot180.png"), ["This text is upside down"]);
    assert_eq!(read("rot270.png"), ["This text stands on its other side"]);
}

#[test]
fn columns() {
    let l = read("columns.png");
    assert_eq!(l.len(), 19, "{l:?}");
    assert_eq!((l[0].as_str(), l[6].as_str(), l[7].as_str()), ("The Daily Example", "in a letter last month.", "Weather for the weekend:"));
    assert_eq!(l[13..], ["Bread", "2.10", "Milk", "1.35", "Cheese", "7.80"]);
}

#[test]
fn scripts() {
    assert_eq!(read("accents.png")[..3], ["Één café, coördinatie, naïef, geüpdatet", "Straße, Übergröße, Ärger", "Français: où, ça, œuvre, élève"]);
    assert_eq!(read("ja.png"), ["今日は天気がいいですね。", "東京都新宿区西新宿二丁目"]);
    assert_eq!(read("ko.png"), ["안녕하세요 반갑습니다", "서울특별시 강남구"]);
    assert_eq!(read("ru.png"), ["Съешь ещё этих мягких французских булок", "да выпей чаю. Москва, 2026 год"]);
    assert_eq!(read("ar.png"), ["مرحبا بالعالم", "اللغة العربية جميلة"]);
    assert_eq!(read("el.png"), ["Καλημέρα κόσμε, τι κάνεις;"]);
    assert_eq!(read("hi.png"), ["नमस्ते दुनिया, आप कैसे हैं"]);
    assert_eq!(read("th.png"), ["สวัสดีชาวโลก ยินดีต้อนรับ"]);
}

#[test]
fn nothing_to_read() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("models");
    let read = |p: &image::RgbImage| splash_ocr::text_in(p, &models).unwrap();
    assert!(read(&image::RgbImage::from_pixel(300, 200, image::Rgb([90, 120, 200]))).is_empty());
    assert!(read(&image::RgbImage::new(1, 1)).is_empty());
    assert!(read(&image::RgbImage::new(5000, 4)).is_empty());
}

/// An app gets the places first: of a large picture two times.
#[test]
fn places_first() {
    let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("models");
    let small = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pictures/small.png")).unwrap().into_rgb8();
    let scale = 1400 / small.width().max(small.height()) + 1;
    let large = image::imageops::resize(&small, small.width() * scale, small.height() * scale, image::imageops::FilterType::Triangle);
    for (picture, told) in [(&small, None), (&large, Some(false))] {
        let steps = std::cell::RefCell::new(vec![]);
        let places = |lines: &[splash_ocr::Line], all: bool| steps.borrow_mut().push((lines.len(), all));
        let lines = splash_ocr::text_in_steps(picture, &models, Some(&places)).unwrap();
        let steps = steps.into_inner();
        assert!(!lines.is_empty() && steps.iter().all(|s| s.0 > 0), "{steps:?}");
        assert!(steps.last().unwrap().1 && steps.last().unwrap().0 >= lines.len());
        if told.is_some() {
            assert_eq!(steps.iter().map(|s| s.1).collect::<Vec<_>>(), [false, true]);
        }
    }
}
