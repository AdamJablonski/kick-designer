//! Peak-normalisation gains. Probing one renders 0.4 s of audio, so a worker thread does it and the
//! audio thread only looks up the result (a miss leaves 0 = the engine probes at the trigger).
use crate::sound::Sound;
use kd_dsp::{Hit, Method, MAX_PARAMS};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread::JoinHandle;

const SIZE: usize = 2048;

struct Job {
    key: u64,
    method: Method,
    params: [f64; MAX_PARAMS],
}

pub struct Norms {
    cache: Box<[(u64, f64)]>,
    asked: Box<[u64]>,
    /// `None` only while dropping.
    jobs: Option<SyncSender<Job>>,
    worker: Option<JoinHandle<()>>,
    done: Receiver<(u64, f64)>,
}

fn hash(method: Method, p: &[f64; MAX_PARAMS]) -> u64 {
    let mut h = 0xcbf29ce484222325u64 ^ method as u64;
    for v in p {
        h = (h ^ v.to_bits()).wrapping_mul(0x100000001b3);
    }
    (h ^ (h >> 29)).max(1)
}

impl Norms {
    pub fn new(sr: f64) -> Norms {
        let (jobs, rx) = sync_channel::<Job>(256);
        let (tx, done) = sync_channel(256);
        // if the thread cannot start, every lookup misses and the engine probes itself
        let worker = std::thread::Builder::new()
            .name("kick-norm".into())
            .stack_size(2 << 20)
            .spawn(move || {
                while let Ok(j) = rx.recv() {
                    let n = Hit::norm(j.method, &j.params, sr);
                    if tx.send((j.key, n)).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Norms {
            cache: vec![(0, 0.0); SIZE].into_boxed_slice(),
            asked: vec![0; SIZE].into_boxed_slice(),
            jobs: Some(jobs),
            worker,
            done,
        }
    }

    pub fn collect(&mut self) {
        while let Ok((key, n)) = self.done.try_recv() {
            self.cache[key as usize % SIZE] = (key, n);
        }
    }

    pub fn fill(&mut self, s: &mut Sound) {
        for e in s.el.iter_mut() {
            if !e.enabled
                || !matches!(
                    e.method,
                    Method::Duffing | Method::Dispersion | Method::Modal
                )
            {
                continue;
            }
            let key = hash(e.method, &e.params);
            let i = key as usize % SIZE;
            if self.cache[i].0 == key {
                e.norm = self.cache[i].1;
            } else if self.asked[i] != key {
                let job = Job {
                    key,
                    method: e.method,
                    params: e.params,
                };
                if self.jobs.as_ref().is_some_and(|j| j.try_send(job).is_ok()) {
                    self.asked[i] = key;
                }
            }
        }
    }
}

impl Drop for Norms {
    /// The MPC unloads the library with the plugin: the worker must be gone by then.
    fn drop(&mut self) {
        self.jobs = None;
        self.done = sync_channel(1).1; // the worker's next send fails, so it stops after one job
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
