# Changelog

## Unreleased

- **The tone fades in and out.** It used to start and stop at full level, which clicked with many lengths and frequencies.
- **`--suspend-cpu` forgets work that is done.** It judges the load of each `--minutes-until-suspend` without sound by itself. The average over the whole silence kept a computer on for days after long work.
- **An endless tone lets the computer suspend.** With `--pulse-duration 0`, `--minutes-until-suspend` never took effect.
- **It never listens to a microphone.** When the output went away, PulseAudio could move rumble to the default microphone, and rumble then suspended the computer during playback. It now follows the default output, also when that comes back under the same name.
- **The tone leaves the volume alone.** With PulseAudio's flat volumes, the first tone turned the output up to 100%.

## v0.4.0

- **Breaking: the project is now called `rumble`.** It continues `rustle`, and the command is `rumble`.
- **Breaking: rumble exits when the audio server goes away.** Run it as a service that restarts it, as the README shows.
- **Breaking: `--suspend-cpu` suspends below the given load.** It used to suspend above it.
- **rumble needs no audio libraries.** It speaks PulseAudio's protocol itself, to PulseAudio or PipeWire, and ships as one static binary.
- **Homebrew installs it.** `brew install --cask romnn/tap/rumble`, on Linux for x86-64 and ARM.
- **No microphone indicator while it only plays.** It listens to the output only with `--minutes-of-silence` or `--minutes-until-suspend`.
- **It hears all of the output.** Silence used to be judged by the lowest 128 Hz alone, so quiet or treble-only sound counted as silence.
