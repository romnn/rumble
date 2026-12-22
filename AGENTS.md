# rustle

Keeps speakers awake by playing an inaudible tone through PulseAudio or PipeWire.

- `crates/rustle/src/main.rs` holds the options and the loop, `audio.rs` the audio server, and
  `tone.rs` the wave.
- Read `adr/` before changing a recorded decision, and write a new ADR to supersede it.
- The command line is the user-facing surface: a patch release keeps every flag and default.
- A change users notice adds a bullet under `## Unreleased` in `CHANGELOG.md`, led by
  `**Breaking:**` when a command line or a default has to change.
- `task lint:fc`, `task test:fc` and `task typos` are the checks CI runs, and
  `task build:goreleaser` builds the binaries a release ships.
