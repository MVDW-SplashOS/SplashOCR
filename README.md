# SplashOCR

Reads the text in pictures, on this computer: nothing is sent anywhere. For
"Text in Picture" in SplashMedia and in Surf.

```
splash-ocr picture.png          # the text
splash-ocr --json picture.png   # and where every line and character is
splash-ocr -                    # a picture from another program
```

- `src/`: the program. It finds the lines (`find.rs`), reads them (`read.rs`),
  also slanted, on their side and upside down, and puts them in the order
  people read them: columns, rows of a table (`order.rs`).
- `client/`: `splash-ocr-client`, the crate for apps. It runs the program and
  knows which characters are under the pointer or selected, where to mark
  them, and what they say. Without GTK: the apps have different versions.

## Models

PaddleOCR's PP-OCRv5 mobile models (Apache-2.0), run by [RTen](https://github.com/robertknight/rten)
on the processor. `models.txt` names them with their revision and checksum;
`./fetch-models.sh` downloads them into `models/`. Scripts: Latin (with all
its accents), Chinese and Japanese, Cyrillic, Korean, Arabic, Devanagari,
Greek and Thai. The longest lines tell which one a picture has; a few words
in another script between them can be left out.

## Building and testing

```
./fetch-models.sh
cargo build --release
SPLASH_OCR_MODELS=models target/release/splash-ocr picture.png
cargo test --workspace --release
```

`SPLASH_OCR` names another program for the apps, `SPLASH_OCR_MODELS` another
folder of models (`/usr/share/splash-ocr`).
