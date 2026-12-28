//! Render a lab patch file to a 24-bit stereo WAV.
//!
//! Usage: kd-render PATCH.json OUT.wav [--notes 0,4,7] [--velocity 0.9] [--seconds 4] [--sr 48000]
//!        kd-render PATCH.json OUT.wav --loop [--seed 1] [--sr 48000]
//!
//! `--loop` renders the patch file's sequencer chain as a seamless loop, like the lab's "Loop WAV".
use kd_host::baked::Baked;
use kd_host::player::render_bars;
use kd_host::seq::render_loop;
use kd_host::{render_hits, write_wav, PatchFile};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: kd-render PATCH.json OUT.wav [--notes 0,4,7] [--velocity 0.9] [--seconds 4] [--sr 48000] [--repeat N --every S]\n       kd-render PATCH.json OUT.wav --loop [--seed 1] [--sr 48000]");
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
    if args.iter().any(|a| a == "--baked") {
        // a bundle from the lab's Bake button, played the way a plugin host drives it: two passes of the
        // chain at the bundle's tempo (or --tempo), the second kept so tails wrap like the lab's Loop WAV
        let b =
            std::sync::Arc::new(Baked::parse(&json, sr as f64).unwrap_or_else(|e| panic!("{e}")));
        let tempo: f64 = opt("--tempo", &b.bpm.to_string()).parse().expect("--tempo");
        let block: usize = opt("--block", "512").parse().expect("--block");
        let bars = b.chain_bars();
        let (mut l, mut r) = render_bars(b, sr as f64, tempo, 2 * bars, 0.0, block);
        let cut = l.len() / 2;
        let (l, r) = (l.split_off(cut), r.split_off(cut));
        let mut out =
            std::io::BufWriter::new(std::fs::File::create(&args[2]).expect("create output"));
        write_wav(&mut out, &l, Some(&r), sr).expect("write wav");
        println!(
            "{} -> {} (baked loop, {bars} bar(s) at {tempo} BPM)",
            args[1], args[2]
        );
        return;
    }
    let file = PatchFile::parse(&json).unwrap_or_else(|e| panic!("bad patch file: {e}"));
    if args.iter().any(|a| a == "--loop") {
        let seed: u64 = opt("--seed", "1").parse().expect("--seed");
        let (l, r, len) = render_loop(&file, sr as f64, seed).unwrap_or_else(|e| panic!("{e}"));
        let mut out =
            std::io::BufWriter::new(std::fs::File::create(&args[2]).expect("create output"));
        write_wav(&mut out, &l, Some(&r), sr).expect("write wav");
        let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
        println!(
            "{} -> {} (loop {len:.3} s, peak {peak:.3})",
            args[1], args[2]
        );
        return;
    }
    let hits: usize = opt("--repeat", "1").parse().expect("--repeat");
    let every: f64 = opt("--every", "0.5").parse().expect("--every");
    let (l, r) = render_hits(&file, &notes, vel, secs, sr as f64, hits, every)
        .unwrap_or_else(|e| panic!("{e}"));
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
