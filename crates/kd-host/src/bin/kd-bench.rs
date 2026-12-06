//! Worst-case CPU benchmark for the Raspberry Pi target: 16 voices, each with 10 elements, kept
//! busy by retriggering, stereo, with the reverb on. Prints the real-time factor (how many times
//! faster than real time the engine renders) for a few element mixes.
//!
//! Usage: kd-bench [--sr 48000] [--seconds 5]
use kd_host::{new_engine, PatchFile};
use std::time::Instant;

fn patch(method: &str, params: &str, n: usize) -> PatchFile {
    let els: Vec<String> = (0..n)
        .map(|i| {
            format!(
                r#"{{"method":"{method}","params":[{params}],"dur_ms":2000,"gain":0.1,"pan":{}}}"#,
                (i as f64 / 4.5) - 1.0
            )
        })
        .collect();
    PatchFile::parse(&format!(
        r#"{{"master":0.5,"reverb":{{"kind":"hall","time":4,"mix":0.1,"damp":0.4}},"patch":[{}]}}"#,
        els.join(",")
    ))
    .expect("bench patch")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |name: &str, d: f64| -> f64 {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(|v| v.parse().expect("number"))
            .unwrap_or(d)
    };
    if args.iter().any(|a| a == "--ftz") {
        // experiment: flush denormals to zero in hardware (x86 only) to see their cost
        #[cfg(target_arch = "x86_64")]
        #[allow(deprecated)]
        unsafe {
            use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
            _mm_setcsr(_mm_getcsr() | 0x8040);
        }
    }
    let sr = opt("--sr", 48000.0);
    let secs = opt("--seconds", 5.0);
    let cases = [
        ("osc x10", patch("osc", "50,4,15,1.5,0.1,3000,6,2", 10)),
        ("fm x10", patch("fm", "60,3,10,1.5,1.41,4,40,0.3,0.1,5,2", 10)),
        (
            "fm4 x10",
            patch("fm4", "60,3,10,1.5,0,1.41,2,3.5,4,2,3,40,80,30,0.3,0.1,5,2", 10),
        ),
        (
            "modal x10",
            patch(
                "modal",
                "80,0.1,50,0.1,5,1.6,2.1,2.3,2.7,3,1.5,1,0.8,0.6,0.4,0.3,1,0.6,0.4,0.3,0.2,0.1",
                10,
            ),
        ),
        (
            "reson x10",
            patch("reson", "150,2,3.1,4.7,6.3,7.9,9.4,11,1.5,1.2,1,0.8,0.6,0.5,0.4,0.3,1,0.7,0.6,0.5,0.4,0.3,0.2,0.1", 10),
        ),
    ];
    println!("16 voices x 10 elements, stereo, hall reverb, {sr} Hz, {secs} s per case");
    for (name, file) in cases {
        let mut e = new_engine(sr);
        file.apply(&mut e, 0.0).expect("apply");
        for _ in 0..16 {
            e.trigger(0.8);
        }
        let n = (secs * sr) as usize;
        let block = 128;
        let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
        let t0 = Instant::now();
        let mut done = 0;
        let mut worst = 0.0f64;
        while done < n {
            if done % (sr as usize / 4) < block {
                e.trigger(0.8); // keep all voices busy (steals the oldest)
            }
            let tb = Instant::now();
            e.process_stereo(&mut l, &mut r);
            worst = worst.max(tb.elapsed().as_secs_f64());
            done += block;
        }
        let el = t0.elapsed().as_secs_f64();
        let budget = block as f64 / sr;
        println!(
            "{name:10} real-time x{:6.1}  ({:4.1} % CPU of one core, worst block {:5.1} % of its budget, voices {})",
            secs / el,
            100.0 * el / secs,
            100.0 * worst / budget,
            e.active_voices()
        );
    }
}
