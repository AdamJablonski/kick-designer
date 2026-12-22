//! What mpc/gen_skin.py needs to lay out the screens: every parameter in index order and the
//! names of each method's parameters.
use kd_mpc::instrument::Instrument;
use kd_mpc::params::Kind;
use serde_json::json;

fn main() {
    // the engine is large: build it on a thread with a roomy stack, as the plugin does
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let k = Instrument::new(44100.0);
            let params: Vec<_> = k
                .defs
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let kind = match d.kind {
                        Kind::Float => "float",
                        Kind::Int => "int",
                        Kind::Bool => "bool",
                        Kind::Choice => "choice",
                    };
                    json!({"index": i, "id": d.id, "kind": kind, "min": d.min, "max": d.max,
                           "choices": d.choices, "value": k.get(i)})
                })
                .collect();
            let spec = &k.shared.spec;
            let methods: Vec<Vec<&str>> = (0..spec.len())
                .map(|m| spec.params(m).iter().map(|p| p.name.as_str()).collect())
                .collect();
            println!("{}", json!({"params": params, "methods": methods}));
        })
        .expect("thread")
        .join()
        .expect("skin data");
}
