# splash-ocr - reads the text in pictures, for SplashMedia and Surf.
# Crates are vendored and the models are in the release tarball: offline build.
export CARGO_HOME="$PWD/.cargo-home"
cargo build --release --offline

install -v -D -m755 target/release/splash-ocr /usr/bin/splash-ocr
install -v -d -m755 /usr/share/splash-ocr
install -v -m644 models/*.onnx models/*.yml models.txt /usr/share/splash-ocr/
