//! One effects chain: granular smear, sample math and quirk, tuned comb and a reverb. The engine has
//! one for the whole sound and [`FX_RACKS`] more that single elements can be sent to.
use kd_dsp::{
    GrainSettings, Granular, MathSettings, Reverb, ReverbKind, ReverbSettings, SampleFx,
    TuneSettings, Tuner,
};

/// Element effect racks (A and B), besides the whole-sound chain.
pub const FX_RACKS: usize = 2;

/// The settings of one chain (everything off = the input passes untouched).
#[derive(Clone, Copy)]
pub struct FxSettings {
    pub reverb: ReverbSettings,
    pub grain: GrainSettings,
    pub math: MathSettings,
    pub tune: TuneSettings,
}

impl FxSettings {
    pub const OFF: FxSettings = FxSettings {
        reverb: ReverbSettings::OFF,
        grain: GrainSettings::OFF,
        math: MathSettings::OFF,
        tune: TuneSettings::OFF,
    };

    pub fn active(&self) -> bool {
        self.reverb.kind != ReverbKind::Off
            || self.grain.amount > 0.0
            || self.math.active()
            || self.tune.amount > 0.0
    }
}

/// The running state of one chain.
pub(crate) struct Chain {
    pub rv: Reverb,
    gr: Granular,
    mx: [SampleFx; 2],
    tn: [Tuner; 2],
    /// A voice has been sent here since the last reset. An unused rack costs no CPU.
    pub fed: bool,
}

impl Chain {
    pub const fn new_const() -> Chain {
        Chain {
            rv: Reverb::new_const(),
            gr: Granular::new_const(),
            mx: [SampleFx::new_const(), SampleFx::new_const()],
            tn: [Tuner::new_const(), Tuner::new_const()],
            fed: false,
        }
    }

    pub fn reset(&mut self) {
        self.rv.reset();
        self.gr.reset();
        for m in self.mx.iter_mut() {
            m.reset();
        }
        for t in self.tn.iter_mut() {
            t.reset();
        }
        self.fed = false;
    }

    /// Everything before the reverb: grains, sample math, tuned comb.
    #[inline]
    pub fn insert(
        &mut self,
        grain: &GrainSettings,
        math: &MathSettings,
        tune: &TuneSettings,
        (l, r): (f32, f32),
        sr: f64,
    ) -> (f64, f64) {
        let (mut dl, mut dr) = (l as f64, r as f64);
        let (gl, gr) = self.gr.tick(grain, l, r, sr);
        if grain.amount > 0.0 {
            dl += gl;
            dr += gr;
        }
        let ml = self.mx[0].tick(math, dl, sr);
        let mr = self.mx[1].tick(math, dr, sr);
        if math.active() {
            (dl, dr) = (ml, mr);
        }
        dl = self.tn[0].tick(tune, dl, sr);
        dr = self.tn[1].tick(tune, dr, sr);
        (dl, dr)
    }

    /// Run a rack over a block in place.
    pub fn process(&mut self, set: &FxSettings, l: &mut [f32], r: &mut [f32], sr: f64) {
        self.rv.configure(set.reverb, sr);
        let reverb_on = set.reverb.kind != ReverbKind::Off;
        for (sl, sr_) in l.iter_mut().zip(r.iter_mut()) {
            let (dl, dr) = self.insert(&set.grain, &set.math, &set.tune, (*sl, *sr_), sr);
            let (wl, wr) = if reverb_on {
                self.rv.tick_stereo(0.5 * (dl + dr))
            } else {
                (0.0, 0.0)
            };
            *sl = (dl + set.reverb.mix * wl) as f32;
            *sr_ = (dr + set.reverb.mix * wr) as f32;
        }
    }
}
