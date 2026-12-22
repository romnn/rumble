# Changelog

## Unreleased

- **Breaking: rustle exits when the audio server goes away.** Run it as a service that restarts it, as the README shows.
- **Breaking: `--suspend-cpu` suspends below the given load.** It used to suspend above it.
- **rustle needs no audio libraries.** It speaks PulseAudio's protocol itself, to PulseAudio or PipeWire, and ships as one static binary.
- **Homebrew installs it.** `brew install --cask romnn/tap/rustle`, on Linux for x86-64 and ARM.
- **No microphone indicator while it only plays.** It listens to the output only with `--minutes-of-silence` or `--minutes-until-suspend`.
- **It hears all of the output.** Silence used to be judged by the lowest 128 Hz alone, so quiet or treble-only sound counted as silence.
