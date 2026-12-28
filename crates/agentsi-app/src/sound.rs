//! Plays a short sound on the default output device: the tones of the alerts. The device opens at
//! the first sound. The audio callback only locks the samples.

use std::sync::{Arc, Mutex, MutexGuard};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

/// The samples per second of a sound.
pub const RATE: u32 = 24_000;

#[derive(Default)]
struct Tape {
    samples: Vec<f32>,
    /// The next sample. It is fractional when the device has another rate.
    at: f64,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Tape>>);

impl Shared {
    fn tape(&self) -> MutexGuard<'_, Tape> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Writes the next samples to every channel of `out`, and silence after the end.
    fn fill(&self, out: &mut [f32], channels: usize, rate: u32) {
        let mut t = self.tape();
        let step = f64::from(RATE) / f64::from(rate.max(1));
        for frame in out.chunks_mut(channels.max(1)) {
            let i = t.at as usize;
            let part = (t.at - i as f64) as f32;
            let now = t.samples.get(i).copied();
            let next = t.samples.get(i + 1).copied().unwrap_or(0.);
            let value = now.map_or(0., |a| a + (next - a) * part);
            if now.is_some() {
                t.at += step;
            }
            frame.fill(value);
        }
    }
}

/// The output device.
#[derive(Default)]
pub struct Speaker {
    shared: Shared,
    stream: Option<cpal::Stream>,
}

impl Speaker {
    /// Plays `samples` in place of what plays.
    pub fn play(&mut self, samples: Vec<f32>) -> Result<(), String> {
        *self.shared.tape() = Tape { samples, at: 0. };
        if self.stream.is_none() {
            self.stream = Some(open(self.shared.clone())?);
        }
        let stream = self.stream.as_ref().ok_or("No audio output device")?;
        stream.play().map_err(|e| e.to_string())
    }

    /// Closes the device. The next sound opens it again.
    pub fn close(&mut self) {
        self.stream = None;
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    shared: Shared,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let (channels, rate) = (config.channels as usize, config.sample_rate);
    let mut scratch: Vec<f32> = Vec::new();
    device
        .build_output_stream(
            *config,
            move |out: &mut [T], _| {
                scratch.resize(out.len(), 0.0);
                shared.fill(&mut scratch, channels, rate);
                out.iter_mut()
                    .zip(&scratch)
                    .for_each(|(o, s)| *o = T::from_sample(*s));
            },
            |e| eprintln!("agentsi-app: the output stream failed: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

fn open(shared: Shared) -> Result<cpal::Stream, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("No audio output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &config, shared),
        SampleFormat::I16 => build::<i16>(&device, &config, shared),
        SampleFormat::I32 => build::<i32>(&device, &config, shared),
        SampleFormat::U16 => build::<u16>(&device, &config, shared),
        SampleFormat::F64 => build::<f64>(&device, &config, shared),
        SampleFormat::U8 => build::<u8>(&device, &config, shared),
        SampleFormat::I8 => build::<i8>(&device, &config, shared),
        SampleFormat::U32 => build::<u32>(&device, &config, shared),
        format => Err(format!("the output device wants samples of type {format}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_plays_once_at_the_rate_of_the_device_and_then_silence() {
        let s = Shared::default();
        *s.tape() = Tape {
            samples: vec![0., 0.5, 1.],
            at: 0.,
        };
        let mut out = [9.; 16];
        s.fill(&mut out, 2, RATE * 2);
        assert_eq!(
            out[..12],
            [0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 0.5, 0.5]
        );
        assert_eq!(out[12..], [0.; 4]);
    }
}
