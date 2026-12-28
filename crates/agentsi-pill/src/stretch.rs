//! Changes the speed of speech and keeps its pitch, while it plays.
//!
//! The method is WSOLA: each step takes the next stretch of the input at the wanted distance,
//! moves it by a few milliseconds to where it looks most like what just played, and crossfades.
//! At a speed of 1 the output is the input. One sentence is one run, so nothing carries over.

/// Seconds of output for each step, and of each crossfade.
const HOP: f32 = 0.015;
/// How far a stretch can move to find its best place, in seconds. It covers one period of a
/// voice of 80 Hz.
const SEARCH: f32 = 0.0125;

#[derive(Debug)]
pub struct Stretch {
    hop: usize,
    search: usize,
    /// Where the next stretch would start with no search.
    target: f64,
    /// Where the output is in the input: the natural next stretch starts here.
    next: usize,
    /// One hop that is ready, and how much of it was taken.
    out: Vec<f32>,
    taken: usize,
    started: bool,
}

impl Stretch {
    pub fn new(rate: u32) -> Stretch {
        let hop = ((rate as f32 * HOP) as usize).max(8);
        Stretch {
            hop,
            search: (rate as f32 * SEARCH) as usize,
            target: 0.0,
            next: 0,
            out: Vec::with_capacity(hop),
            taken: 0,
            started: false,
        }
    }

    /// Starts a new input. It keeps the memory: the audio thread allocates nothing.
    pub fn reset(&mut self) {
        self.target = 0.0;
        self.next = 0;
        self.out.clear();
        self.taken = 0;
        self.started = false;
    }

    /// How much of the input has played.
    pub fn consumed(&self) -> usize {
        self.next - (self.out.len() - self.taken).min(self.next)
    }

    /// The next sample of `input` at `speed`, or `None` at its end.
    pub fn next(&mut self, input: &[f32], speed: f32) -> Option<f32> {
        if self.taken == self.out.len() && !self.step(input, speed) {
            return None;
        }
        let sample = self.out[self.taken];
        self.taken += 1;
        Some(sample)
    }

    /// Makes one hop of output. `false` at the end of the input.
    fn step(&mut self, input: &[f32], speed: f32) -> bool {
        self.out.clear();
        self.taken = 0;
        if self.next >= input.len() || self.target >= input.len() as f64 {
            return false;
        }
        let at = |i: usize| input.get(i).copied().unwrap_or(0.0);
        let natural = self.next;
        let start = if !self.started || speed == 1.0 {
            // The natural continuation is the input itself.
            natural
        } else {
            self.best(input, natural)
        };
        self.started = true;
        // The end of the input ends the output, with no silence added.
        let len = self.hop.min(input.len() - start.max(natural));
        for i in 0..len {
            let t = i as f32 / self.hop as f32;
            let old = at(natural + i);
            self.out.push(if start == natural {
                old
            } else {
                old + (at(start + i) - old) * t
            });
        }
        self.next = start + self.hop;
        self.target = if speed == 1.0 {
            self.next as f64
        } else {
            self.target + self.hop as f64 * f64::from(speed)
        };
        len > 0
    }

    /// The start near the target whose samples look most like the natural continuation.
    fn best(&self, input: &[f32], natural: usize) -> usize {
        let last = input.len() - 1;
        let target = self.target as usize;
        let low = target.saturating_sub(self.search).min(last);
        let high = (target + self.search).min(last);
        // Every fourth place, then each place near the winner.
        let coarse = self.closest(input, natural, (low..=high).step_by(4));
        self.closest(
            input,
            natural,
            coarse.saturating_sub(3).max(low)..=(coarse + 3).min(high),
        )
    }

    /// The candidate with the highest normalized correlation with the hop at `natural`.
    fn closest(
        &self,
        input: &[f32],
        natural: usize,
        candidates: impl Iterator<Item = usize>,
    ) -> usize {
        let mut best = (f32::MIN, natural);
        let reference = &input[natural..(natural + self.hop).min(input.len())];
        for start in candidates {
            let window = &input[start..(start + self.hop).min(input.len())];
            let (mut dot, mut power) = (0.0f32, 1e-6f32);
            for (a, b) in reference.iter().zip(window).step_by(2) {
                dot += a * b;
                power += b * b;
            }
            let score = dot / power.sqrt();
            if score > best.0 {
                best = (score, start);
            }
        }
        best.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 24_000;

    fn run(input: &[f32], mut speed: impl FnMut(usize) -> f32) -> Vec<f32> {
        let mut s = Stretch::new(RATE);
        let mut out = Vec::new();
        while let Some(x) = s.next(input, speed(out.len())) {
            out.push(x);
        }
        out
    }

    /// A voiced sound: a tone with overtones.
    fn voice(hz: f32, seconds: f32) -> Vec<f32> {
        (0..(RATE as f32 * seconds) as usize)
            .map(|i| {
                let t = i as f32 / RATE as f32 * std::f32::consts::TAU * hz;
                0.5 * t.sin() + 0.25 * (2.0 * t).sin() + 0.12 * (3.0 * t).sin()
            })
            .collect()
    }

    /// The pitch by autocorrelation, in Hz.
    fn pitch(samples: &[f32]) -> f32 {
        let mid = &samples[samples.len() / 4..samples.len() * 3 / 4];
        let score = |lag: usize| -> f32 {
            let n = mid.len() - 400;
            (0..n).map(|i| mid[i] * mid[i + lag]).sum()
        };
        let scores: Vec<f32> = (40..400).map(score).collect();
        let top = scores.iter().copied().fold(0.0, f32::max);
        // Two periods fit as well as one. The first peak is the pitch.
        let near = scores.iter().position(|s| *s > 0.95 * top).unwrap();
        let peak = scores[near..(near + 40).min(scores.len())]
            .iter()
            .copied()
            .fold(0.0, f32::max);
        let lag = 40 + near + scores[near..].iter().position(|s| *s == peak).unwrap();
        RATE as f32 / lag as f32
    }

    #[test]
    fn a_speed_of_1_gives_the_input() {
        let input = voice(150.0, 0.5);
        assert_eq!(run(&input, |_| 1.0), input);
    }

    #[test]
    fn a_new_speed_changes_the_length_and_not_the_pitch() {
        for hz in [90.0, 150.0, 240.0] {
            let input = voice(hz, 1.0);
            for speed in [0.75, 1.25, 1.5, 2.0] {
                let out = run(&input, |_| speed);
                let ratio = input.len() as f32 / out.len() as f32;
                assert!(
                    (ratio / speed - 1.0).abs() < 0.06,
                    "{hz} Hz at {speed}: {ratio}"
                );
                let heard = pitch(&out);
                assert!(
                    (heard / hz - 1.0).abs() < 0.03,
                    "{hz} Hz at {speed}: {heard} Hz"
                );
            }
        }
    }

    #[test]
    fn a_change_while_it_plays_makes_no_click() {
        let input = voice(150.0, 2.0);
        let steps = |s: &[f32]| {
            s.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max)
        };
        let out = run(&input, |n| match n {
            0..8000 => 1.0,
            8000..16000 => 2.0,
            16000..24000 => 0.75,
            _ => 1.0,
        });
        assert!(
            steps(&out) < 1.5 * steps(&input),
            "{} {}",
            steps(&out),
            steps(&input)
        );
        assert!((pitch(&out) / 150.0 - 1.0).abs() < 0.03);
    }

    #[test]
    fn short_and_silent_inputs_end() {
        for n in [0, 1, 7, 100, 359, 361] {
            for speed in [0.75, 1.0, 2.0] {
                let out = run(&vec![0.0; n], |_| speed);
                assert!(out.len() <= n * 2 + 360, "{n} at {speed}: {}", out.len());
                assert_eq!(out.is_empty(), n == 0);
            }
        }
    }
}
