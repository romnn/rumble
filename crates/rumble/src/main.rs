//! Keeps speakers from falling asleep by playing an inaudible tone.

mod audio;
mod tone;

use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use clap::Parser;
use color_eyre::eyre::{self, WrapErr as _};
use log::{debug, info};
use sysinfo::System;

use crate::audio::{Listener, Server};
use crate::tone::Tone;

// musl's own allocator serializes every allocation and holds on to freed memory.
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Keeps speakers from falling asleep by playing an inaudible tone.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Length of each tone in seconds, or 0 to play without a pause
    #[arg(short = 'd', long, default_value = "1", value_parser = parse_seconds)]
    pulse_duration: Duration,

    /// Frequency of the tone in Hz
    #[arg(short = 'f', long, default_value_t = 20.0)]
    frequency: f32,

    /// Amplitude of the tone, such as 0.01 for 1%
    #[arg(short = 'a', long, default_value_t = 0.05)]
    amplitude: f32,

    /// Minutes without sound until the tone plays, or 0 to play it whether there is sound or not
    #[arg(short = 's', long, default_value_t = 0)]
    minutes_of_silence: u64,

    /// Minutes without sound until `systemctl suspend`, or 0 to never suspend
    #[arg(long, default_value_t = 0)]
    minutes_until_suspend: u64,

    /// Suspend only if the busiest core averaged at most this many percent, or 0 for any load
    #[arg(long, default_value_t = 0.0)]
    suspend_cpu: f32,

    /// Level from which the output counts as playing sound, where 1.0 is full scale
    #[arg(short = 't', long, default_value_t = 0.001)]
    threshold: f32,

    /// Seconds between two checks, and between two tones
    #[arg(short = 'i', long, default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    check_interval: u64,
}

impl Args {
    /// Returns whether anything depends on hearing silence.
    ///
    /// Desktops show a microphone indicator while a program listens, even to an output.
    fn listens(&self) -> bool {
        self.minutes_of_silence > 0 || self.minutes_until_suspend > 0
    }
}

fn parse_seconds(text: &str) -> eyre::Result<Duration> {
    Ok(Duration::try_from_secs_f32(text.parse()?)?)
}

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes.saturating_mul(60))
}

fn main() -> eyre::Result<()> {
    color_eyre::install()?;
    env_logger::init();
    futures::executor::block_on(run(&Args::parse()))
}

/// Runs until the audio server is gone or refuses a request.
async fn run(args: &Args) -> eyre::Result<()> {
    let server = Server::connect()?;
    let tone = Tone {
        frequency_hz: args.frequency,
        amplitude: args.amplitude,
    };
    let check_interval = Duration::from_secs(args.check_interval);
    let mut listener = None;
    let mut load = Load::new();
    let mut last_signal = Instant::now();
    let mut last_sound = Instant::now();

    loop {
        sleep(check_interval);

        if args.listens() {
            let listener = follow_default_output(&server, &mut listener).await?;
            let level = listener.take_level();
            debug!("level {level}, silent for {:?}", last_sound.elapsed());
            if level >= args.threshold {
                last_signal = Instant::now();
                last_sound = Instant::now();
                load = Load::new();
            }
        }

        if last_signal.elapsed() >= minutes(args.minutes_of_silence) {
            debug!("playing {tone:?} for {:?}", args.pulse_duration);
            server.play(tone, args.pulse_duration).await?;
            last_signal = Instant::now();
            if let Some(listener) = &listener {
                // The end of the tone still arrives a moment later, and is not sound to wait for.
                sleep(Duration::from_secs(1));
                listener.take_level();
            }
        }

        if args.minutes_until_suspend > 0 {
            load.sample();
            let idle = args.suspend_cpu == 0.0 || load.average() <= args.suspend_cpu;
            if idle && last_sound.elapsed() >= minutes(args.minutes_until_suspend) {
                suspend()?;
                last_sound = Instant::now();
                load = Load::new();
            }
        }
    }
}

/// Returns a listener on the default output, replacing one on an output that is no longer it.
async fn follow_default_output<'a>(
    server: &Server,
    listener: &'a mut Option<Listener>,
) -> eyre::Result<&'a Listener> {
    let monitor = server.default_monitor().await?;
    // The stream of an output that is gone has ended, so there is nothing to wait for.
    listener.take_if(|listener| listener.source() != monitor);
    if let Some(listener) = listener {
        Ok(listener)
    } else {
        info!("listening to source {monitor}");
        Ok(listener.insert(server.listen().await?))
    }
}

fn suspend() -> eyre::Result<()> {
    info!("suspending");
    let status = Command::new("systemctl")
        .arg("suspend")
        .status()
        .wrap_err("failed to run systemctl")?;
    eyre::ensure!(status.success(), "failed to suspend: {status}");
    Ok(())
}

/// The load of the busiest core, averaged over the current silence.
struct Load {
    system: System,
    sum_percent: f32,
    samples: f32,
}

impl Load {
    fn new() -> Self {
        let mut system = System::new();
        // Usage is measured between two refreshes, so the first only sets the start.
        system.refresh_cpu_usage();
        Self {
            system,
            sum_percent: 0.0,
            samples: 0.0,
        }
    }

    fn sample(&mut self) {
        self.system.refresh_cpu_usage();
        self.sum_percent += self
            .system
            .cpus()
            .iter()
            .map(sysinfo::Cpu::cpu_usage)
            .fold(0.0, f32::max);
        self.samples += 1.0;
    }

    fn average(&self) -> f32 {
        self.sum_percent / self.samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listens_only_when_silence_matters() {
        let listens = |args: &[&str]| {
            Args::try_parse_from(["rumble"].iter().chain(args))
                .unwrap()
                .listens()
        };
        assert!(!listens(&[]));
        assert!(listens(&["-s", "10"]));
        assert!(listens(&["--minutes-until-suspend", "30"]));
    }

    #[test]
    fn refuses_a_length_that_is_no_duration() {
        assert!(Args::try_parse_from(["rumble", "-d", "-1"]).is_err());
        assert!(Args::try_parse_from(["rumble", "-d=-1"]).is_err());
        assert!(Args::try_parse_from(["rumble", "-i", "0"]).is_err());
    }
}
