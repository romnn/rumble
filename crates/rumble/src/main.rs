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
    let mut cpu = Cpu::new();
    let mut last_signal = Instant::now();
    let mut silence = Silence {
        start: Instant::now(),
        load: Load::default(),
    };
    // Kept, because dropping it would stop the tone.
    let mut endless_tone = None;

    loop {
        sleep(check_interval);

        if args.listens() {
            let listener = follow_default_output(&server, &mut listener).await?;
            let level = listener.take_level();
            debug!("level {level}");
            // An endless tone is part of what the output plays, but it is not sound to wait for.
            let own_level = endless_tone.as_ref().map_or(0.0, |_| tone.amplitude);
            if level - own_level >= args.threshold {
                last_signal = Instant::now();
                silence.restart(Instant::now());
            }
        }

        if args.minutes_until_suspend > 0 {
            silence.load.add(cpu.busiest_core_percent());
            let length = minutes(args.minutes_until_suspend);
            if let Some(load) = silence.finish(Instant::now(), length) {
                debug!("silent for {length:?}, with the busiest core at {load}%");
                if args.suspend_cpu == 0.0 || load <= args.suspend_cpu {
                    suspend()?;
                }
            }
        }

        if endless_tone.is_none() && last_signal.elapsed() >= minutes(args.minutes_of_silence) {
            debug!("playing {tone:?} for {:?}", args.pulse_duration);
            let playing = server.play(tone, args.pulse_duration).await?;
            if args.pulse_duration.is_zero() && args.minutes_until_suspend > 0 {
                endless_tone = Some(playing);
                continue;
            }
            playing.finish().await?;
            last_signal = Instant::now();
            if let Some(listener) = &listener {
                // The end of the tone still arrives a moment later, and is not sound to wait for.
                sleep(Duration::from_secs(1));
                listener.take_level();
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
    if let Some(current) = listener
        && !current.hears(monitor).await
    {
        *listener = None;
    }
    if let Some(listener) = listener {
        Ok(listener)
    } else {
        info!("listening to source {monitor}");
        Ok(listener.insert(server.listen(monitor).await?))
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

/// A stretch of time without sound, and how busy the computer was during it.
struct Silence {
    start: Instant,
    load: Load,
}

impl Silence {
    fn restart(&mut self, now: Instant) {
        *self = Self {
            start: now,
            load: Load::default(),
        };
    }

    /// Returns the average load once the silence has lasted for `length`, and starts the next one.
    ///
    /// Work that ended long ago therefore never counts against a later silence.
    fn finish(&mut self, now: Instant, length: Duration) -> Option<f32> {
        if now.duration_since(self.start) < length {
            return None;
        }
        let average = self.load.average();
        self.restart(now);
        Some(average)
    }
}

/// An average of load samples in percent.
#[derive(Default)]
struct Load {
    sum_percent: f32,
    samples: f32,
}

impl Load {
    fn add(&mut self, percent: f32) {
        self.sum_percent += percent;
        self.samples += 1.0;
    }

    fn average(&self) -> f32 {
        self.sum_percent / self.samples
    }
}

/// The processor's usage, measured from one reading to the next.
struct Cpu {
    system: System,
}

impl Cpu {
    fn new() -> Self {
        let mut system = System::new();
        // The first reading only sets the start.
        system.refresh_cpu_usage();
        Self { system }
    }

    fn busiest_core_percent(&mut self) -> f32 {
        self.system.refresh_cpu_usage();
        self.system
            .cpus()
            .iter()
            .map(sysinfo::Cpu::cpu_usage)
            .fold(0.0, f32::max)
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

    /// The load of each silence of an hour, for a computer that is busy for some hours first.
    #[test]
    fn work_that_ended_does_not_count_against_a_later_silence() {
        let begin = Instant::now();
        let hour = Duration::from_secs(3600);
        let mut silence = Silence {
            start: begin,
            load: Load::default(),
        };
        let mut loads = Vec::new();
        // Ten and a half busy hours, then nothing but a little background work.
        for second in 1..=13 * 3600 {
            let now = begin + Duration::from_secs(second);
            silence.load.add(if second <= 37_800 { 100.0 } else { 5.0 });
            loads.extend(silence.finish(now, hour));
        }

        assert_eq!(loads.len(), 13);
        assert!(loads[..10].iter().all(|load| *load > 99.0), "{loads:?}");
        // The hour in which the work ended is half busy, and the next one is idle.
        assert!((45.0..60.0).contains(&loads[10]), "{loads:?}");
        assert!(loads[11] < 6.0, "{loads:?}");
    }

    #[test]
    fn sound_starts_the_silence_over() {
        let begin = Instant::now();
        let after = |seconds| begin + Duration::from_secs(seconds);
        let mut silence = Silence {
            start: begin,
            load: Load::default(),
        };
        silence.load.add(100.0);
        silence.restart(after(50));
        silence.load.add(5.0);

        assert!(silence.finish(after(60), Duration::from_secs(60)).is_none());
        let load = silence.finish(after(110), Duration::from_secs(60)).unwrap();
        assert!((load - 5.0).abs() < f32::EPSILON);
    }
}
