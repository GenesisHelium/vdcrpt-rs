# vdcrpt-rs

Video corruptor. Note: can produce loud audio and flashing imagery.

Download releases at https://branchpanic.itch.io/vdcrpt.

This repository contains a Rust rewrite of the original .NET version:

- `vdcrpt` (library, `src/lib.rs`): loads videos through FFmpeg, caches the raw AVI data, corrupts bytes, and re-renders.
- `vdcrpt` (desktop binary, `src/bin/vdcrpt.rs`): the GUI, built with [egui](https://github.com/emilk/egui) / eframe.
- `vdcrpt-cli` (`src/bin/vdcrpt-cli.rs`): command line interface.

## Building

Requirements:

- Rust (stable, 1.95 or newer) and Cargo
- FFmpeg on `PATH` for development builds
  - Release archives from `inv dist` bundle `ffmpeg` next to the binary, which vdcrpt prefers automatically.

```sh
cargo run --release                      # desktop app (egui)
cargo run --release --no-default-features --bin vdcrpt-cli -- --help
cargo test                               # all tests, including the GUI binary
cargo test --no-default-features --lib --bin vdcrpt-cli   # core + CLI only, skips GUI deps
cargo build --release --bin vdcrpt       # release binary at target/release/vdcrpt(.exe)
```

The desktop app keeps the original UI: dark theme, presets, drag and drop, open result, auto-open when finished, and optional save dialog.

### Command line

```text
vdcrpt-cli <input> <output> [OPTIONS]

  -o, --overwrite                  Whether or not to overwrite existing outputs
  -v, --vcodec <vcodec>            Video codec to use during corruption [default: mpeg4]
  -a, --acodec <acodec>            Audio codec to use during corruption [default: pcm_mulaw]
  -i, --iterations <iterations>    Number of iterations [default: 20]
  -s, --chunk-size <chunk-size>    Repetition chunk size in bytes [default: 5000]
  -r, --min-repetitions <n>        Minimum number of repetitions [default: 10]
  -R, --max-repetitions <n>        Maximum number of repetitions [default: 20]
```

## Release Instructions

*For development builds, use `cargo build`. These steps are only necessary for producing self-contained archives.*

After installing the requirements below, run `inv clean dist` on the platform you want to deploy for.

### Requirements

- rust/cargo
- python
  - invoke (`pip install invoke`)
- wget
- 7z (Windows, macOS)
- tar (Linux)

Other dependencies (ffmpeg, AppImage tool) will be downloaded to the temp/ directory.

Static FFmpeg builds are downloaded from:
- Windows: https://www.gyan.dev/ffmpeg/builds/ffmpeg-git-essentials.7z
- macOS: https://evermeet.cx/ffmpeg/get
- Linux: https://johnvansickle.com/ffmpeg/builds/ffmpeg-git-amd64-static.tar.xz

The desktop binary and bundled FFmpeg are placed in `dist/vdcrpt-<version>-<runtime>/` and zipped into `dist/vdcrpt-<version>-<runtime>.zip`. `inv dist -r <runtime>` only builds for the host platform; run it on the platform you want to deploy for.
