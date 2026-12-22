# 1. Speak the PulseAudio protocol in Rust, so one static binary ships

**Status:** accepted · **Date:** 2026-12-22

## Context

A binary that links `libpulse` or ALSA needs those libraries and their headers wherever it is built,
and needs the distribution's own copies where it runs, since ALSA loads its PipeWire plugin at
runtime. A static musl binary cannot load such a plugin at all.

## Decision

rumble reaches the audio server through the `pulseaudio` crate, which speaks PulseAudio's protocol
over its Unix socket without any C library. PipeWire serves the same protocol. rumble therefore
ships for Linux only, as static musl binaries for x86-64 and ARM.

## Consequences

- Building needs no audio development package, and one binary runs on every distribution.
- A dependency that links an audio library, such as `cpal` or `rodio`, would undo this.
- A system with ALSA alone, without PulseAudio or PipeWire, is not supported.
