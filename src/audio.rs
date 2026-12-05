use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, SampleFormat, SizedSample,
};

type Queue = Arc<Mutex<VecDeque<f32>>>;

const SOURCE_RATE: f64 = 44100.0;
/// ~50 ms of silence so the callback never starves between video frames.
const PREFILL_FRAMES: usize = 2205;
/// Hard cap (~185 ms) in case the emulator runs faster than real time.
const MAX_FRAMES: usize = 8192;

pub struct AudioOutput {
    _stream: cpal::Stream,
    queue: Queue,
}

impl AudioOutput {
    pub fn new() -> Option<Self> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let supported = device.default_output_config().ok()?;
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let queue: Queue = Arc::new(Mutex::new(VecDeque::new()));
        queue
            .lock()
            .unwrap()
            .resize(PREFILL_FRAMES * 2, 0.0);

        let stream = match sample_format {
            SampleFormat::F32 => build::<f32>(&device, &config, queue.clone()),
            SampleFormat::I16 => build::<i16>(&device, &config, queue.clone()),
            SampleFormat::U16 => build::<u16>(&device, &config, queue.clone()),
            other => {
                eprintln!("audio: unsupported sample format {other:?}");
                return None;
            }
        }?;

        stream.play().ok()?;

        eprintln!(
            "audio: {} Hz, {} channel(s), {:?}",
            config.sample_rate.0, config.channels, sample_format
        );

        Some(AudioOutput {
            _stream: stream,
            queue,
        })
    }

    pub fn push(&mut self, samples: &[f32]) {
        let mut queue = self.queue.lock().unwrap();
        queue.extend(samples.iter().copied());

        // If the producer ever gets ahead (e.g. a long stall or a display
        // running much faster than real time), resync in one go instead of
        // dropping a frame every callback, which would sound choppy.
        if queue.len() > MAX_FRAMES * 2 {
            let keep = PREFILL_FRAMES * 2;
            let excess = queue.len() - keep;
            queue.drain(..excess);
        }
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    queue: Queue,
) -> Option<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let base_ratio = SOURCE_RATE / config.sample_rate.0 as f64;
    let target = PREFILL_FRAMES as isize;
    let mut resampler = Resampler::new();
    let debug = std::env::var_os("PS1_AUDIO_DEBUG").is_some();
    let mut debug_frames = 0u64;
    let mut debug_starved = 0u64;

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let mut queue = queue.lock().unwrap();

                for frame in data.chunks_mut(channels) {
                    // Nudge the playback rate a hair to keep the queue around
                    // the target latency and absorb clock drift.
                    let queued = (queue.len() / 2) as isize;
                    let ratio = if queued > target + 1024 {
                        base_ratio * 1.002
                    } else if queued < target - 1024 {
                        base_ratio * 0.998
                    } else {
                        base_ratio
                    };

                    let (left, right) = resampler.next(&mut queue, ratio);

                    if debug {
                        debug_frames += 1;
                        if queue.len() < 4 {
                            debug_starved += 1;
                        }
                        if debug_frames >= 48000 {
                            eprintln!(
                                "audio debug frames={} starved={} queued={}",
                                debug_frames,
                                debug_starved,
                                queue.len() / 2
                            );
                            debug_frames = 0;
                            debug_starved = 0;
                        }
                    }

                    if channels == 1 {
                        frame[0] = T::from_sample((left + right) * 0.5);
                    } else {
                        frame[0] = T::from_sample(left);
                        frame[1] = T::from_sample(right);

                        for sample in frame.iter_mut().skip(2) {
                            *sample = T::from_sample(0.0);
                        }
                    }
                }
            },
            |err| eprintln!("audio stream error: {err}"),
            None,
        )
        .ok()
}

struct Resampler {
    current: [f32; 2],
    next: [f32; 2],
    position: f64,
    primed: bool,
}

impl Resampler {
    fn new() -> Self {
        Resampler {
            current: [0.0; 2],
            next: [0.0; 2],
            position: 0.0,
            primed: false,
        }
    }

    fn pull(queue: &mut VecDeque<f32>) -> [f32; 2] {
        [
            queue.pop_front().unwrap_or(0.0),
            queue.pop_front().unwrap_or(0.0),
        ]
    }

    fn next(&mut self, queue: &mut VecDeque<f32>, ratio: f64) -> (f32, f32) {
        // Underrun: drop the interpolation history so playback resumes cleanly
        // when samples arrive again.
        if queue.len() < 4 {
            self.primed = false;
            self.position = 0.0;
        }

        if !self.primed {
            self.current = Self::pull(queue);
            self.next = Self::pull(queue);
            self.primed = true;
        }

        let t = self.position as f32;
        let left = self.current[0] + (self.next[0] - self.current[0]) * t;
        let right = self.current[1] + (self.next[1] - self.current[1]) * t;

        self.position += ratio;
        while self.position >= 1.0 {
            self.position -= 1.0;
            self.current = self.next;
            self.next = Self::pull(queue);
        }

        (left, right)
    }
}
