use std::time::Instant;

use fathomdigital_dsp::Spectrum;

fn main() {
    let len = 4096;
    let mut spec = Spectrum::new(len).expect("plan");
    let samples = vec![0.0_f32; len];
    let mut power = vec![0.0_f32; len / 2];
    let rounds = 50;
    let start = Instant::now();
    for _ in 0..rounds {
        spec.power(&samples, &mut power).expect("power");
    }
    let elapsed = start.elapsed();
    println!("spectrum {len} x {rounds}: {elapsed:?}");
}
