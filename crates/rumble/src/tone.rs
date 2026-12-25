//! The sine wave that keeps a speaker awake.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::Duration;

/// How long a tone takes to reach its full level, and to fall silent again at its end.
///
/// A tone that starts or stops at full level clicks, which is far easier to hear than its wave.
const FADE: Duration = Duration::from_millis(100);

/// A sine wave.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tone {
    pub(crate) frequency_hz: f32,
    /// The highest level the wave reaches, where 1.0 is full scale.
    pub(crate) amplitude: f32,
}

impl Tone {
    /// Returns the wave's samples for `duration`, or endlessly when it is zero.
    ///
    /// The wave fades in and out, over half its length each when it is short.
    pub(crate) fn samples(
        self,
        sample_rate: u32,
        duration: Duration,
    ) -> impl Iterator<Item = f32> + Send + use<> {
        let sample_time = Duration::from_secs(1).div_f64(sample_rate.into());
        let samples_in = |time: Duration| time.as_nanos() * u128::from(sample_rate) / 1_000_000_000;

        // Seconds per sample times the frequency is the part of a cycle each sample advances.
        let step = self.frequency_hz * sample_time.as_secs_f32();
        let mut cycle = 0.0_f32;

        let mut left = (!duration.is_zero()).then(|| samples_in(duration));
        let fade = left.map_or(FADE, |_| FADE.min(duration / 2));
        let fade_samples = samples_in(fade);
        let fade_step = sample_time.div_duration_f32(fade);
        let mut faded_in = 0.0_f32;
        std::iter::from_fn(move || {
            if let Some(left) = &mut left {
                *left = left.checked_sub(1)?;
            }
            let ends = left.is_some_and(|left| left < fade_samples);
            faded_in = (faded_in + if ends { -fade_step } else { fade_step }).clamp(0.0, 1.0);
            // A quarter of a sine wave, squared, starts and ends level, so the fade has no corners.
            let gain = (faded_in * FRAC_PI_2).sin().powi(2);
            let sample = self.amplitude * gain * (cycle * TAU).sin();
            cycle = (cycle + step).fract();
            Some(sample)
        })
    }
}

/// Takes one frequency out of a signal and leaves the rest of it nearly as it is.
///
/// This is the usual second-order notch filter, about 10 Hz wide.
/// It needs a tenth of a second to settle.
pub(crate) struct Notch {
    /// Twice the cosine of the angle that the frequency turns by from one sample to the next.
    turn: f64,
    /// Half the notch's width as an angle, which is also how fast the filter settles.
    width: f64,
    /// The last two samples that went in and came out, the newer one first.
    before: [f64; 2],
    after: [f64; 2],
}

impl Notch {
    pub(crate) fn new(frequency_hz: f32, sample_rate: u32) -> Self {
        let angle =
            |frequency_hz: f64| std::f64::consts::TAU * frequency_hz / f64::from(sample_rate);
        Self {
            turn: 2.0 * angle(frequency_hz.into()).cos(),
            width: angle(5.0),
            before: [0.0; 2],
            after: [0.0; 2],
        }
    }

    pub(crate) fn filter(&mut self, sample: f32) -> f64 {
        let sample = f64::from(sample);
        let [before, long_before] = self.before;
        let [after, long_after] = self.after;
        let filtered = (sample - self.turn * before + long_before + self.turn * after
            - (1.0 - self.width) * long_after)
            / (1.0 + self.width);
        self.before = [sample, before];
        self.after = [filtered, after];
        filtered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: Tone = Tone {
        frequency_hz: 20.0,
        amplitude: 0.05,
    };

    #[test]
    fn a_tone_lasts_its_duration_and_stays_within_its_amplitude() {
        let samples: Vec<f32> = TONE.samples(48_000, Duration::from_millis(500)).collect();
        assert_eq!(samples.len(), 24_000);

        let peak = samples.iter().copied().map(f32::abs).fold(0.0, f32::max);
        assert!((0.0499..=0.0501).contains(&peak), "peak {peak}");
    }

    /// Neither the start nor the end jumps, wherever in the wave the length ends.
    #[test]
    fn a_tone_fades_in_and_out() {
        for (frequency_hz, milliseconds) in [(20.0, 1000), (25.0, 250), (20.0, 230), (20.0, 60)] {
            let tone = Tone {
                frequency_hz,
                ..TONE
            };
            let mut samples = vec![0.0];
            samples.extend(tone.samples(48_000, Duration::from_millis(milliseconds)));
            samples.push(0.0);

            // The steepest step of the wave itself, and a little for the fade on top of it.
            let steepest = 1.2 * tone.amplitude * TAU * frequency_hz / 48_000.0;
            for (before, after) in samples.iter().zip(&samples[1..]) {
                assert!(
                    (after - before).abs() <= steepest,
                    "{frequency_hz} Hz for {milliseconds} ms jumps from {before} to {after}"
                );
            }

            // The first and last two milliseconds are next to silent.
            let edge = tone.amplitude / 10.0;
            let (start, end) = (&samples[..100], &samples[samples.len() - 100..]);
            assert!(start.iter().chain(end).all(|sample| sample.abs() < edge));
        }
    }

    /// The speaker hears the requested frequency: one second of 20 Hz rises through zero 20 times.
    #[test]
    fn a_tone_has_its_frequency() {
        let samples: Vec<f32> = TONE.samples(48_000, Duration::from_secs(1)).collect();
        let rises = samples
            .windows(2)
            .filter(|pair| matches!(pair, [before, after] if *before <= 0.0 && *after > 0.0))
            .count();
        assert!((20..=21).contains(&rises), "{rises} rises");
    }

    #[test]
    fn a_zero_duration_never_ends() {
        assert_eq!(
            TONE.samples(48_000, Duration::ZERO).take(100_000).count(),
            100_000
        );
    }
}
