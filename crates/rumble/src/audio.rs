//! Playing to and listening on the default output of a PulseAudio server, or of PipeWire's
//! PulseAudio interface.

use std::ffi::{CStr, CString};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use color_eyre::eyre::{self, OptionExt as _, WrapErr as _};
use pulseaudio::protocol::{self, stream::BufferAttr};
use pulseaudio::{AsPlaybackSource as _, Client, RecordStream};

use crate::tone::Tone;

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

    pub(crate) async fn default_sink(&self) -> eyre::Result<CString> {
        self.client
            .server_info()
            .await
            .wrap_err("failed to ask for the default output")?
            .default_sink_name
            .ok_or_eyre("there is no default output")
    }

    /// Plays the tone on the default output, and returns once it has been heard to its end.
    pub(crate) async fn play(&self, tone: Tone, duration: Duration) -> eyre::Result<()> {
        let params = protocol::PlaybackStreamParams {
            sample_spec: mono(PLAYBACK_RATE),
            channel_map: protocol::ChannelMap::mono(),
            cvolume: Some(protocol::ChannelVolume::norm(1)),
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
        stream.play_all().await.wrap_err("failed to play the tone")
    }

    /// Starts listening to what `sink` plays.
    pub(crate) async fn listen(&self, sink: CString) -> eyre::Result<Listener> {
        let level = Arc::new(AtomicU32::new(0));
        let params = protocol::RecordStreamParams {
            sample_spec: mono(LISTEN_RATE),
            channel_map: protocol::ChannelMap::mono(),
            source_name: Some(monitor_of(&sink)?),
            buffer_attr: BufferAttr {
                // A tenth of a second, so that the level is never long out of date.
                fragment_size: LISTEN_RATE / 10 * 4,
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
                    level.fetch_max(peak(bytes).to_bits(), Ordering::Relaxed);
                }
            })
            .await
            .wrap_err_with(|| format!("failed to listen to {}", sink.to_string_lossy()))?;
        Ok(Listener {
            sink,
            level,
            stream,
        })
    }
}

/// Measures how loud an output plays.
pub(crate) struct Listener {
    sink: CString,
    level: Arc<AtomicU32>,
    stream: RecordStream,
}

impl Listener {
    pub(crate) fn sink(&self) -> &CStr {
        &self.sink
    }

    /// Returns the highest level since the last call, where 1.0 is full scale.
    pub(crate) fn take_level(&self) -> f32 {
        f32::from_bits(self.level.swap(0, Ordering::Relaxed))
    }

    pub(crate) async fn stop(self) -> eyre::Result<()> {
        self.stream
            .delete()
            .await
            .wrap_err("failed to stop listening")
    }
}

fn mono(sample_rate: u32) -> protocol::SampleSpec {
    protocol::SampleSpec {
        format: protocol::SampleFormat::Float32Le,
        channels: 1,
        sample_rate,
    }
}

/// Returns the source that carries what a sink plays.
fn monitor_of(sink: &CStr) -> eyre::Result<CString> {
    let mut name = sink.to_bytes().to_vec();
    name.extend_from_slice(b".monitor");
    CString::new(name).wrap_err("the output's name holds a zero byte")
}

fn peak(bytes: &[u8]) -> f32 {
    let (samples, _) = bytes.as_chunks::<BYTES_PER_SAMPLE>();
    samples
        .iter()
        .map(|sample| f32::from_le_bytes(*sample).abs())
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_is_the_loudest_sample_whatever_its_sign() {
        let bytes: Vec<u8> = [0.1_f32, -0.5, 0.25]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        assert_eq!(peak(&bytes).to_bits(), 0.5_f32.to_bits());
        assert_eq!(peak(&[]).to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_sinks_monitor_carries_its_name() {
        assert_eq!(
            monitor_of(c"speaker").unwrap().as_c_str(),
            c"speaker.monitor"
        );
    }
}
