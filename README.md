# SplashOCR

Reads the text in pictures, on this computer: nothing is sent anywhere. For
"Text in Picture" in SplashMedia and in Surf. And cuts an object out of a
picture (`splash-cut`), for holding the pointer on it in SplashMedia.

```
splash-ocr picture.png          # the text
splash-ocr --json picture.png   # and where every line and character is
splash-ocr -                    # a picture from another program
```

- `src/`: the program. It finds the lines (`find.rs`), reads them (`read.rs`),
  also slanted, on their side and upside down, and puts them in the order
  people read them: columns, rows of a table (`order.rs`). Each line is read
  on a processor of its own, many at once.
- `client/`: `splash-ocr-client`, the crate for apps. It runs the program and
  knows which characters are under the pointer or selected, where to mark
  them, and what they say. Without GTK: the apps have different versions.
  A reading can stand still while another picture goes first
  (`read_as_told`), and ends with its app.
  Where there is text is known after some 60 ms, what it says some 100 to 300
  ms later: `read_in_steps` tells the places first, so that selecting can
  begin (`SPLASH_OCR_STEPS=1` has the program write them, as lines `places 0|1
  [quads]` before the rest; 1 when that is all of them). `gentle` is for
  pictures that nobody waits for yet.
  `over.rs` is for a translation in the place of the text: what is behind each
  line, which colour its letters have, and how new words go over the lines.
  `tongue.rs` tells the language of a few words, as on a sign.

- `cut/`: `splash-cut`. `splash-cut picture.png X Y out.png` saves the object
  at that pixel, with nothing around it; `splash-cut picture.png around X,Y
  X,Y X,Y… out.png` what this line goes around.

## Objects

`splash-cut -` reads a picture once and answers for any point of it
(`client/src/cut.rs`: `Cutter`). The first look takes most of a second, a
point after that some 40 ms. The model gives three masks, from a part to the
whole, 256 pixels wide. `mask.rs` takes the largest that is certain (the car,
not its wheel; one it doubts is asked about again), only the piece at the
point, and nothing when that is background. Then the object is looked at once
more from closer by, and `edge.rs` moves its edge to where the picture
changes.

A line `around X,Y X,Y…` instead of a point is drawn around something
(`Cutter::around`, `ring.rs`). The model gets the box around it as a hint, and
of its masks the one counts that is inside the line and reaches it on all
sides: one that goes on outside is of something else. What is outside is cut
off. When no mask is good enough, all that is inside the line comes off.

## What was read, kept

`client/src/saved.rs` keeps what was read in a file of the user (`keep`,
`kept`), of a film for each moment. The words are with the file, in its
extended attribute `user.splashos.text`: `{"of": [size, seconds, nanoseconds],
"words": [[moment, words], …]}`, 3 kB at most. A search finds them with
`words(file)` and has to read nothing. Where each letter is goes to
`~/.cache/splash-ocr`. Neither counts once the file was changed; its content
and date stay as they are.

## Models

PaddleOCR's PP-OCRv5 mobile models (Apache-2.0), run by [RTen](https://github.com/robertknight/rten)
on the processor. `models.txt` names them with their revision and checksum;
`./fetch-models.sh` downloads them into `models/`. Scripts: Latin (with all
its accents), Chinese and Japanese, Cyrillic, Korean, Arabic, Devanagari,
Greek and Thai. The longest lines tell which one a picture has; a few words
in another script between them can be left out.

For objects: Meta's Segment Anything 2.1, tiny, 8 bits (Apache-2.0), as
converted by the ONNX community; `models-cut.txt`, into `models/cut/`.

## Building and testing

```
./fetch-models.sh
cargo build --release --workspace
SPLASH_OCR_MODELS=models target/release/splash-ocr picture.png
cargo test --workspace --release
```

`SPLASH_OCR` names another program for the apps, `SPLASH_OCR_MODELS` another
folder of models (`/usr/share/splash-ocr`); `SPLASH_CUT` and
`SPLASH_CUT_MODELS` (`/usr/share/splash-cut`) are the same for objects.
