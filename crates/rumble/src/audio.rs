//! Playing to and listening on the default output of a PulseAudio server, or of PipeWire's
//! PulseAudio interface.

use std::ffi::CString;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use color_eyre::eyre::{self, OptionExt as _, WrapErr as _};
use pulseaudio::protocol::{self, stream::BufferAttr, stream::StreamFlags};
use pulseaudio::{AsPlaybackSource as _, Client, PlaybackStream, RecordStream};

use crate::tone::{Notch, Tone};

/// The rate the tone is generated at, which every server plays without much resampling.
const PLAYBACK_RATE: u32 = 48_000;

/// The rate the output is listened to at, enough to tell sound from silence.
const LISTEN_RATE: u32 = 8_000;

const BYTES_PER_SAMPLE: usize = size_of::<f32>();

/// A connection to the audio server.
pub(crate) struct Server {
    client: Client,
}

impl Server {
    pub(crate) fn connect() -> eyre::Result<Self> {
        let client =
            Client::from_env(c"rumble").wrap_err("failed to connect to the audio server")?;
        Ok(Self { client })
    }

    /// Returns the index of the source that carries what the default output plays.
    ///
    /// An output that went away and came back has a new one, even under the same name.
    pub(crate) async fn default_monitor(&self) -> eyre::Result<u32> {
        let server = self
            .client
            .server_info()
            .await
            .wrap_err("failed to look up the default output")?;
        let name = server
            .default_sink_name
            .ok_or_eyre("the audio server has no default output")?;
        // The output's own description has this index too, but the crate cannot read one that
        // offers TrueHD or DTS-HD.
        let monitor = CString::new([name.as_bytes(), b".monitor"].concat())?;
        self.client
            .lookup_source_by_name(monitor)
            .await
            .wrap_err("failed to look up the default output")
    }

    /// Starts to play the tone on the default output.
    pub(crate) async fn play(&self, tone: Tone, duration: Duration) -> eyre::Result<Playing> {
        let params = protocol::PlaybackStreamParams {
            sample_spec: mono(PLAYBACK_RATE),
            channel_map: protocol::ChannelMap::mono(),
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            ..Default::default()
        };
        let mut samples = tone.samples(PLAYBACK_RATE, duration);
        // Writing nothing ends the stream.
        let source = move |buffer: &mut [u8]| {
            let mut written = 0;
            let (slots, _) = buffer.as_chunks_mut::<BYTES_PER_SAMPLE>();
            for (slot, sample) in slots.iter_mut().zip(&mut samples) {
                *slot = sample.to_le_bytes();
                written += BYTES_PER_SAMPLE;
            }
            written
        };
        let stream = self
            .client
            .create_playback_stream(params, source.as_playback_source())
            .await
            .wrap_err("failed to open the output")?;
        Ok(Playing { stream })
    }

    /// Starts listening to the output whose monitor is `monitor`, for everything but `tone`.
    pub(crate) async fn listen(&self, monitor: u32, tone: Tone) -> eyre::Result<Listener> {
        let level = Arc::new(AtomicU64::new(0));
        let mut notch = Notch::new(tone.frequency_hz, LISTEN_RATE);
        let params = protocol::RecordStreamParams {
            sample_spec: mono(LISTEN_RATE),
            channel_map: protocol::ChannelMap::mono(),
            source_index: Some(monitor),
            buffer_attr: BufferAttr {
                // A tenth of a second, so that the level is never long out of date.
                fragment_size: LISTEN_RATE / 10 * 4,
                ..Default::default()
            },
            flags: StreamFlags {
                // Without it, PulseAudio moves the stream to the default source, often a microphone,
                // when the output goes away.
                no_move: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let stream = self
            .client
            .create_record_stream(params, {
                let level = Arc::clone(&level);
                move |bytes: &[u8]| {
                    // The bits of non-negative floats sort as the floats themselves do.
                    level.fetch_max(peak(bytes, &mut notch).to_bits(), Ordering::Relaxed);
                }
            })
            .await
            .wrap_err("failed to listen to the output")?;
        Ok(Listener {
            monitor,
            level,
            stream,
        })
    }
}

/// A tone that plays until it ends or this is dropped.
pub(crate) struct Playing {
    stream: PlaybackStream,
}

impl Playing {
    /// Returns once the tone has been heard to its end.
    pub(crate) async fn finish(self) -> eyre::Result<()> {
        self.stream
            .play_all()
            .await
            .wrap_err("failed to play the tone")
    }
}

/// Measures how loud one output plays, and hears nothing more once that output is gone.
pub(crate) struct Listener {
    /// The output's monitor.
    monitor: u32,
    level: Arc<AtomicU64>,
    stream: RecordStream,
}

impl Listener {
    /// Returns whether it still hears the output whose monitor is `monitor`.
    pub(crate) async fn hears(&self, monitor: u32) -> bool {
        // The crate does not tell when the server ends a stream, but the server no longer knows it.
        self.monitor == monitor && self.stream.timing_info().await.is_ok()
    }

    /// Returns the highest level since the last call, where 1.0 is full scale.
    pub(crate) fn take_level(&self) -> f64 {
        f64::from_bits(self.level.swap(0, Ordering::Relaxed))
    }
}

fn mono(sample_rate: u32) -> protocol::SampleSpec {
    protocol::SampleSpec {
        format: protocol::SampleFormat::Float32Le,
        channels: 1,
        sample_rate,
    }
}

fn peak(bytes: &[u8], notch: &mut Notch) -> f64 {
    let (samples, _) = bytes.as_chunks::<BYTES_PER_SAMPLE>();
    samples
        .iter()
        .map(|sample| notch.filter(f32::from_le_bytes(*sample)).abs())
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: Tone = Tone {
        frequency_hz: 20.0,
        amplitude: 0.05,
    };

    /// Returns the level of the last tenth of a second of these samples, as a listener takes it.
    fn level(samples: impl Iterator<Item = f32>) -> f64 {
        let bytes: Vec<u8> = samples.flat_map(f32::to_le_bytes).collect();
        let mut notch = Notch::new(TONE.frequency_hz, LISTEN_RATE);
        bytes
            .chunks(LISTEN_RATE as usize / 10 * BYTES_PER_SAMPLE)
            .map(|fragment| peak(fragment, &mut notch))
            .last()
            .unwrap()
    }

    /// Whatever the output's volume makes of the tone, only other sound has a level.
    #[test]
    fn the_tone_itself_has_no_level() {
        let second = LISTEN_RATE as usize;
        for volume in [0.1, 1.0, 1.5] {
            let tone = || {
                TONE.samples(LISTEN_RATE, Duration::ZERO)
                    .take(second)
                    .map(move |sample| sample * volume)
            };
            assert!(level(tone()) < 0.0001, "the tone at volume {volume}");

            let other = Tone {
                frequency_hz: 440.0,
                amplitude: 0.01,
            };
            let both = tone().zip(other.samples(LISTEN_RATE, Duration::ZERO));
            let heard = level(both.map(|(tone, other)| tone + other));
            assert!((0.0095..0.0105).contains(&heard), "heard {heard}");
        }
    }

    #[test]
    fn a_level_is_the_loudest_sample_whatever_its_sign() {
        // Too short for the filter to change much.
        let heard = level([0.1_f32, -0.5, 0.25].into_iter());
        assert!((0.49..0.51).contains(&heard), "heard {heard}");
        assert_eq!(level([0.0_f32].into_iter()).to_bits(), 0.0_f64.to_bits());
    }
}
