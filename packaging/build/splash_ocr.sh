# splash-ocr - reads the text in pictures, for SplashMedia and Surf; and
# splash-cut, which cuts an object out of one.
# Crates are vendored and the models are in the release tarball: offline build.
export CARGO_HOME="$PWD/.cargo-home"
cargo build --release --offline --workspace

install -v -D -m755 target/release/splash-ocr /usr/bin/splash-ocr
install -v -D -m755 target/release/splash-cut /usr/bin/splash-cut
install -v -d -m755 /usr/share/splash-ocr /usr/share/splash-cut
install -v -m644 models/*.onnx models/*.yml models.txt /usr/share/splash-ocr/
install -v -m644 models/cut/* models-cut.txt /usr/share/splash-cut/
