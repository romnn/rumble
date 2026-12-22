//! The sine wave that keeps a speaker awake.

use std::f32::consts::TAU;
use std::time::Duration;

/// A sine wave.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tone {
    pub(crate) frequency_hz: f32,
    /// The highest level the wave reaches, where 1.0 is full scale.
    pub(crate) amplitude: f32,
}

impl Tone {
    /// Returns the wave's samples for `duration`, or endlessly when it is zero.
    pub(crate) fn samples(
        self,
        sample_rate: u32,
        duration: Duration,
    ) -> impl Iterator<Item = f32> + Send + use<> {
        // Seconds per sample times the frequency is the part of a cycle each sample advances.
        let step = self.frequency_hz
            * Duration::from_secs(1)
                .div_f64(sample_rate.into())
                .as_secs_f32();
        let mut left = (!duration.is_zero())
            .then(|| duration.as_nanos() * u128::from(sample_rate) / 1_000_000_000);
        let mut cycle = 0.0_f32;
        std::iter::from_fn(move || {
            if let Some(left) = &mut left {
                *left = left.checked_sub(1)?;
            }
            let sample = self.amplitude * (cycle * TAU).sin();
            cycle = (cycle + step).fract();
            Some(sample)
        })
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
