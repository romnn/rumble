<h1 align="center">rumble</h1>

<p align="center">Keeps speakers awake with a tone you cannot hear.</p>

<p align="center">
    <a href="#install">Install</a> · <a href="#example">Example</a> ·
    <a href="#options">Options</a>
</p>

<p align="center">
    <a href="https://github.com/romnn/rumble/actions/workflows/build.yaml"
        ><img
            alt="build status"
            src="https://img.shields.io/github/actions/workflow/status/romnn/rumble/build.yaml?branch=main&label=build"
    /></a>
    <a href="https://github.com/romnn/rumble/actions/workflows/test.yaml"
        ><img
            alt="test status"
            src="https://img.shields.io/github/actions/workflow/status/romnn/rumble/test.yaml?branch=main&label=test"
    /></a>
    <a href="https://deps.rs/repo/github/romnn/rumble"
        ><img alt="dependency status" src="https://deps.rs/repo/github/romnn/rumble/status.svg"
    /></a>
</p>

Many active speakers switch to standby after a few minutes without sound, with no setting to turn
that off. The start of the next sound is then lost, and a speaker with a built-in microphone may
take the microphone down with it. `rumble` prevents that from the computer the speaker is connected
to.

**Good for**

- Speakers and soundbars on a Linux desktop or media PC that go to sleep on their own.
- USB speakers whose microphone disappears while they sleep.

**Not for**

- Speakers that are not the default output: the tone goes only there.
- macOS and Windows. On Windows, [Sound Keeper](https://github.com/vrubleg/soundkeeper) does this.

## Install

Pick one:

```bash
# With Homebrew
brew install --cask romnn/tap/rumble

# From source, which compiles it and takes about a minute
cargo install --locked --git https://github.com/romnn/rumble rumble
```

It needs PulseAudio, or PipeWire with `pipewire-pulse`, and no other library.

## Example

1. Run it, and leave your speaker without sound for longer than it usually stays awake:

    ```bash
    rumble
    ```

2. Once that works, keep it running as a service in `~/.config/systemd/user/rumble.service`:

    ```ini
    [Unit]
    Description=Keep the speakers awake
    After=pipewire-pulse.service

    [Service]
    # Where Homebrew installs it; `cargo install` uses %h/.cargo/bin/rumble
    ExecStart=/home/linuxbrew/.linuxbrew/bin/rumble
    # rumble exits when the audio server restarts
    Restart=always
    RestartSec=5

    [Install]
    WantedBy=default.target
    ```

3. Start it now and at every login:

    ```bash
    systemctl --user enable --now rumble.service
    ```

## Options

By default, `rumble` plays one second of a 20 Hz tone at 5% amplitude, pauses for a second, and
repeats. `rumble --help` lists every option.

```bash
# The speaker still falls asleep: play a louder tone
rumble --amplitude 0.1

# You can hear the tone: play a quieter one
rumble --amplitude 0.02

# Play only after 10 minutes without sound
rumble --minutes-of-silence 10

# Also suspend the computer after an hour without sound, unless a core is busier than 20%
rumble --minutes-of-silence 10 --minutes-until-suspend 60 --suspend-cpu 20
```

With `--minutes-of-silence` or `--minutes-until-suspend`, `rumble` listens to what the speaker
plays, so your desktop may show its microphone indicator. It never records a microphone.

## License

GPL-3.0-only. Based on [rasmus-kirk/rustle](https://github.com/rasmus-kirk/rustle).
