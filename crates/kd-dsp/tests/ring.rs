use kd_dsp::{BeaterKind, BodyRing, Contact};

fn peaks(kind: BeaterKind, h: f64, v: f64) -> (f64, f64) {
    let sr = 48000.0;
    let mut c = Contact::new(kind, h, v, sr, 1);
    let mut r = BodyRing::new(kind, h, v, sr);
    let (mut tick, mut ring) = (0.0f64, 0.0f64);
    for _ in 0..48000 {
        let (f, l) = c.tick();
        tick = tick.max(l.abs());
        ring = ring.max(r.tick(f).abs());
    }
    (tick, ring)
}

#[test]
fn the_ring_is_as_loud_as_the_tick_and_scales_with_velocity() {
    for k in [
        BeaterKind::Felt,
        BeaterKind::Wood,
        BeaterKind::Plastic,
        BeaterKind::MetalBall,
    ] {
        let (t, r) = peaks(k, 0.5, 1.0);
        let (_, soft) = peaks(k, 0.5, 0.3);
        println!("{k:?} tick {t:.3} ring {r:.3} soft ring {soft:.3}");
        assert!(r > 0.3 * t && r < 3.0 * t, "{k:?}: ring {r} vs tick {t}");
        assert!(soft < r, "{k:?}: soft hits ring less");
    }
}
