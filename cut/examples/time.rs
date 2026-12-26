//! How long each step takes: time PICTURE X Y
use std::time::Instant;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let p = image::open(&a[0]).unwrap().into_rgb8();
    let at = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let t = Instant::now();
    let eye = splash_cut::Eye::open(&splash_cut::models()).unwrap();
    println!("load {:?}", t.elapsed());
    for _ in 0..2 {
        let t = Instant::now();
        let seen = eye.look(&p).unwrap();
        println!("look {:?}", t.elapsed());
        let t = Instant::now();
        let f = eye.object(&p, &seen, at).unwrap().unwrap();
        println!("object {:?}", t.elapsed());
        let t = Instant::now();
        println!("closer {} {:?}", eye.closer(&p, &f).unwrap().is_some(), t.elapsed());
    }
}
