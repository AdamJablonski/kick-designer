//! Render a lab patch file to a 24-bit stereo WAV.
//!
//! Usage: kd-render PATCH.json OUT.wav [--notes 0,4,7] [--velocity 0.9] [--seconds 4] [--sr 48000]
use kd_host::{render_chord, write_wav, PatchFile};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: kd-render PATCH.json OUT.wav [--notes 0,4,7] [--velocity 0.9] [--seconds 4] [--sr 48000]");
        std::process::exit(2);
    }
    let opt = |name: &str, d: &str| -> String {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
            .unwrap_or_else(|| d.to_string())
    };
    let notes: Vec<f64> = opt("--notes", "0")
        .split(',')
        .map(|s| s.trim().parse().expect("--notes: numbers"))
        .collect();
    let vel: f64 = opt("--velocity", "0.9").parse().expect("--velocity");
    let secs: f64 = opt("--seconds", "4").parse().expect("--seconds");
    let sr: u32 = opt("--sr", "48000").parse().expect("--sr");
    let json = std::fs::read_to_string(&args[1]).expect("read patch file");
    let file = PatchFile::parse(&json).unwrap_or_else(|e| panic!("bad patch file: {e}"));
    let (l, r) =
        render_chord(&file, &notes, vel, secs, sr as f64).unwrap_or_else(|e| panic!("{e}"));
    let mut out = std::io::BufWriter::new(std::fs::File::create(&args[2]).expect("create output"));
    write_wav(&mut out, &l, Some(&r), sr).expect("write wav");
    let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
    println!(
        "{} -> {} ({} notes, {:.2} s, peak {:.3})",
        args[1],
        args[2],
        notes.len(),
        secs,
        peak
    );
}
