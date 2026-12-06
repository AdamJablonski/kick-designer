//! Live host: plays a lab patch file (patch + kit) from MIDI, OSC and the console through an audio
//! output (ALSA on a Raspberry Pi).
//!
//!   kd-play patch.json [--device NAME] [--buffer FRAMES] [--midi NAME | --no-midi] [--osc PORT]
//!   kd-play --list
//!
//! Console: `n <note> [vel]` plays, `m <master>` sets the level, `r` reloads the file, `q` quits.
//! Threads: the audio callback owns the engine and only pops commands from a lock-free ring (no
//! locks, no allocation); MIDI, OSC and the console share the control side (`Rig`) behind a mutex
//! and push fully prepared sounds.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use kd_host::control::{self, Ctl};
use kd_host::seq::{bar_events, Event, Rand};
use kd_host::{new_engine, osc, BusSettings, PatchFile, Prepared, Rig};
use std::io::BufRead;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

// Large by design: a prepared sound travels by value so the audio thread never frees a Box.
#[allow(clippy::large_enum_variant)]
enum Msg {
    Trigger(Prepared, f64),
    Master(f64),
    Bus(BusSettings),
    /// A sequencer trigger at an absolute output frame.
    At(Event),
    /// Drop scheduled triggers (sequencer stop); sounding voices ring out.
    Clear,
}

/// Sequencer playback state on the control side: bars are scheduled one bar ahead as absolute frames
/// of the audio clock (`clock`, advanced by the audio callback), so timing does not depend on
/// this thread's wake-ups.
struct Sched {
    playing: bool,
    /// Index into the chain of the next bar to schedule, and its start frame.
    bar: usize,
    next: u64,
    rand: Rand,
}

struct Control {
    rig: Rig,
    tx: rtrb::Producer<Msg>,
    path: String,
    clock: Arc<AtomicU64>,
    sr: f64,
    sched: Sched,
}

impl Control {
    fn handle(&mut self, c: Ctl) {
        let msg = match c {
            Ctl::Note { note, vel } => match self.rig.sound(note) {
                Ok(p) => Msg::Trigger(p, vel),
                Err(e) => return eprintln!("note {note}: {e}"),
            },
            Ctl::Master(v) => Msg::Master(v),
            Ctl::Play => {
                if self.rig.file.seq.is_none() {
                    return eprintln!("no sequencer in {}", self.path);
                }
                let now = self.clock.load(Ordering::Relaxed);
                self.sched = Sched {
                    playing: true,
                    bar: 0,
                    next: now + (0.05 * self.sr) as u64,
                    rand: Rand::new(1),
                };
                return eprintln!("play");
            }
            Ctl::Stop => {
                self.sched.playing = false;
                eprintln!("stop");
                Msg::Clear
            }
            Ctl::Bpm(b) => {
                if let Some(s) = self.rig.file.seq.as_mut() {
                    s.bpm = b;
                }
                return eprintln!("bpm {b} (from the next bar)");
            }
            Ctl::Reload => match load(&self.path) {
                Ok(f) => {
                    let bus = f.bus();
                    self.rig.set_file(f);
                    eprintln!("reloaded {}", self.path);
                    Msg::Bus(bus)
                }
                Err(e) => return eprintln!("reload failed: {e}"),
            },
        };
        self.send(msg);
    }

    fn send(&mut self, msg: Msg) {
        if self.tx.push(msg).is_err() {
            eprintln!("command queue full: dropped");
        }
    }

    /// Schedule bars until one bar of audio is queued ahead of the audio clock.
    fn tick(&mut self) {
        if !self.sched.playing {
            return;
        }
        let Some(seq) = self.rig.file.seq.clone() else {
            return;
        };
        let chain = seq.chain_of();
        if chain.is_empty() {
            return;
        }
        let bar_frames = (seq.bar_dur() * self.sr) as u64;
        let now = self.clock.load(Ordering::Relaxed);
        while self.sched.next <= now + bar_frames {
            let p = chain[self.sched.bar % chain.len()];
            let start = self.sched.next as f64 / self.sr;
            let rand = &mut self.sched.rand;
            match bar_events(&mut self.rig, &seq, p, start, self.sr, &mut || {
                rand.uniform()
            }) {
                Ok(ev) => {
                    for e in ev {
                        self.send(Msg::At(e));
                    }
                }
                Err(e) => {
                    eprintln!("sequencer: {e}");
                    self.sched.playing = false;
                    return;
                }
            }
            self.sched.bar += 1;
            self.sched.next += bar_frames;
        }
    }
}

fn load(path: &str) -> Result<PatchFile, String> {
    PatchFile::parse(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)
}

struct Args {
    file: Option<String>,
    device: Option<String>,
    buffer: Option<u32>,
    midi: Option<String>,
    no_midi: bool,
    osc: Option<u16>,
    list: bool,
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        file: None,
        device: None,
        buffer: None,
        midi: None,
        no_midi: false,
        osc: None,
        list: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        let mut val = |n: &str| it.next().ok_or(format!("{n} needs a value"));
        match x.as_str() {
            "--device" => a.device = Some(val("--device")?),
            "--buffer" => a.buffer = Some(val("--buffer")?.parse().map_err(|_| "--buffer FRAMES")?),
            "--midi" => a.midi = Some(val("--midi")?),
            "--no-midi" => a.no_midi = true,
            "--osc" => a.osc = Some(val("--osc")?.parse().map_err(|_| "--osc PORT")?),
            "--list" => a.list = true,
            "-h" | "--help" => return Err(String::new()),
            f if !f.starts_with('-') && a.file.is_none() => a.file = Some(f.to_string()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

fn main() {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            eprintln!("usage: kd-play patch.json [--device NAME] [--buffer FRAMES] [--midi NAME | --no-midi] [--osc PORT]\n       kd-play --list");
            std::process::exit(2);
        }
    };
    if let Err(e) = run(a) {
        eprintln!("kd-play: {e}");
        std::process::exit(1);
    }
}

fn run(a: Args) -> Result<(), String> {
    let host = cpal::default_host();
    if a.list {
        println!("audio outputs ({}):", host.id().name());
        for d in host.output_devices().map_err(|e| e.to_string())? {
            println!("  {}", d.name().unwrap_or_default());
        }
        let mi = midir::MidiInput::new("kd-play").map_err(|e| e.to_string())?;
        println!("MIDI inputs:");
        for p in mi.ports() {
            println!("  {}", mi.port_name(&p).unwrap_or_default());
        }
        return Ok(());
    }
    let path = a.file.clone().ok_or("no patch file (see --help)")?;
    let file = load(&path)?;

    let device = match &a.device {
        Some(n) => host
            .output_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().map(|x| x.contains(n.as_str())).unwrap_or(false))
            .ok_or(format!("no audio output matching {n:?} (see --list)"))?,
        None => host
            .default_output_device()
            .ok_or("no default audio output")?,
    };
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let mut config: cpal::StreamConfig = supported.config();
    if let Some(n) = a.buffer {
        config.buffer_size = cpal::BufferSize::Fixed(n);
    }
    let sr = config.sample_rate.0 as f64;

    let (tx, rx) = rtrb::RingBuffer::<Msg>::new(2048);
    let mut engine = new_engine(sr);
    file.bus().load(&mut engine);
    let mut rig = Rig::new(file, sr);
    let t0 = Instant::now();
    let kit_keys: Vec<i32> = rig.file.kit.keys().filter_map(|k| k.parse().ok()).collect();
    rig.warm(kit_keys.into_iter().chain(-12..=24));
    eprintln!(
        "prepared notes in {:.0} ms",
        t0.elapsed().as_secs_f64() * 1e3
    );
    let clock = Arc::new(AtomicU64::new(0));
    let ctl = Arc::new(Mutex::new(Control {
        rig,
        tx,
        path,
        clock: clock.clone(),
        sr,
        sched: Sched {
            playing: false,
            bar: 0,
            next: 0,
            rand: Rand::new(1),
        },
    }));
    {
        let c = ctl.clone();
        std::thread::spawn(move || loop {
            c.lock().unwrap().tick();
            std::thread::sleep(std::time::Duration::from_millis(20));
        });
    }

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => stream::<f32>(&device, &config, engine, rx, clock),
        cpal::SampleFormat::I16 => stream::<i16>(&device, &config, engine, rx, clock),
        cpal::SampleFormat::I32 => stream::<i32>(&device, &config, engine, rx, clock),
        f => return Err(format!("unsupported sample format {f:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    eprintln!(
        "audio: {} · {} Hz · {} ch · buffer {:?}",
        device.name().unwrap_or_default(),
        config.sample_rate.0,
        config.channels,
        config.buffer_size
    );

    // MIDI in (kept alive by `_midi`)
    let _midi = if a.no_midi {
        None
    } else {
        midi(&ctl, a.midi.as_deref())
    };
    // OSC over UDP
    if let Some(port) = a.osc {
        let sock = std::net::UdpSocket::bind(("0.0.0.0", port)).map_err(|e| e.to_string())?;
        eprintln!("OSC: udp {port} · /kd/note <note> [vel] · /kd/master <v> · /kd/reload · /kd/play · /kd/stop · /kd/bpm <v>");
        let c = ctl.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while let Ok(n) = sock.recv(&mut buf) {
                for m in osc::decode(&buf[..n]).unwrap_or_default() {
                    if let Some(x) = control::from_osc(&m) {
                        c.lock().unwrap().handle(x);
                    }
                }
            }
        });
    }

    eprintln!("console: n <note> [vel] · m <master> · r (reload) · p (play/stop sequencer) · b <bpm> · q (quit)");
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let w: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| w.get(i).and_then(|s| s.parse::<f64>().ok());
        let c = match w.first().copied() {
            Some("q") => return Ok(()),
            Some("n") => num(1).map(|n| Ctl::Note {
                note: n.round() as i32,
                vel: num(2).unwrap_or(0.9).clamp(0.0, 1.0),
            }),
            Some("m") => num(1).map(|v| Ctl::Master(v.clamp(0.0, 2.0))),
            Some("r") => Some(Ctl::Reload),
            Some("p") => Some({
                if ctl.lock().unwrap().sched.playing {
                    Ctl::Stop
                } else {
                    Ctl::Play
                }
            }),
            Some("b") => num(1).map(|v| Ctl::Bpm(v.clamp(40.0, 300.0))),
            _ => None,
        };
        match c {
            Some(c) => ctl.lock().unwrap().handle(c),
            None if !line.trim().is_empty() => eprintln!("?"),
            None => {}
        }
    }
    // stdin closed (e.g. running as a service): keep playing from MIDI / OSC
    loop {
        std::thread::park();
    }
}

fn midi(ctl: &Arc<Mutex<Control>>, want: Option<&str>) -> Option<midir::MidiInputConnection<()>> {
    let mi = match midir::MidiInput::new("kd-play") {
        Ok(m) => m,
        Err(e) => {
            eprintln!("MIDI unavailable: {e}");
            return None;
        }
    };
    let ports = mi.ports();
    let port = ports.into_iter().find(|p| {
        let n = mi.port_name(p).unwrap_or_default();
        match want {
            Some(w) => n.contains(w),
            None => !n.contains("Midi Through"),
        }
    });
    let Some(port) = port else {
        eprintln!(
            "MIDI: no input{}",
            want.map(|w| format!(" matching {w:?}")).unwrap_or_default()
        );
        return None;
    };
    let name = mi.port_name(&port).unwrap_or_default();
    let c = ctl.clone();
    match mi.connect(
        &port,
        "kd-play-in",
        move |_, bytes, _| {
            if let Some(x) = control::from_midi(bytes) {
                c.lock().unwrap().handle(x);
            }
        },
        (),
    ) {
        Ok(conn) => {
            eprintln!("MIDI: {name} (note 60 = the patch, CC7 = master)");
            Some(conn)
        }
        Err(e) => {
            eprintln!("MIDI: {e}");
            None
        }
    }
}

/// The output stream: pop commands, render stereo in blocks, write interleaved (mono devices get
/// the mid signal, extra channels silence).
fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut engine: Box<kd_engine::Engine>,
    mut rx: rtrb::Consumer<Msg>,
    clock: Arc<AtomicU64>,
) -> Result<cpal::Stream, String> {
    const BLOCK: usize = 1024;
    let ch = config.channels as usize;
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut pending: Vec<Event> = Vec::with_capacity(4096);
    let mut pos: u64 = 0;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                while let Ok(m) = rx.pop() {
                    match m {
                        Msg::Trigger(p, vel) => {
                            p.load(&mut engine);
                            engine.trigger(vel);
                        }
                        Msg::Master(v) => engine.master = v,
                        Msg::Bus(b) => b.load(&mut engine),
                        Msg::At(e) => {
                            // sorted insert; no allocation while within the reserved capacity
                            if pending.len() < pending.capacity() {
                                pending.push(e);
                                pending.sort_unstable_by_key(|x| x.frame);
                            }
                        }
                        Msg::Clear => pending.clear(),
                    }
                }
                for frame_block in data.chunks_mut(BLOCK * ch) {
                    let total = frame_block.len() / ch;
                    let mut done = 0;
                    while done < total {
                        // fire what is due, then render up to the next event (or the block end)
                        let mut fired = 0;
                        while fired < pending.len() && pending[fired].frame <= pos {
                            pending[fired].sound.load(&mut engine);
                            engine.trigger(pending[fired].vel);
                            fired += 1;
                        }
                        pending.drain(..fired);
                        let mut n = total - done;
                        if let Some(e) = pending.first() {
                            n = n.min((e.frame - pos) as usize);
                        }
                        engine.process_stereo(&mut l[..n], &mut r[..n]);
                        for (i, f) in frame_block[done * ch..(done + n) * ch]
                            .chunks_mut(ch)
                            .enumerate()
                        {
                            if ch == 1 {
                                f[0] = T::from_sample(0.5 * (l[i] + r[i]));
                                continue;
                            }
                            f[0] = T::from_sample(l[i]);
                            f[1] = T::from_sample(r[i]);
                            for x in &mut f[2..] {
                                *x = T::from_sample(0.0);
                            }
                        }
                        done += n;
                        pos += n as u64;
                    }
                }
                clock.store(pos, Ordering::Relaxed);
            },
            |e| eprintln!("audio: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
