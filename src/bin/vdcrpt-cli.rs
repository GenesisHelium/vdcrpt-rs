use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use vdcrpt::{repeat, Video};

/// Video corruptor. Can produce loud audio and flashing imagery.
#[derive(Parser, Debug)]
#[command(name = "vdcrpt-cli", version, about)]
struct Args {
    /// Video to corrupt.
    input: PathBuf,

    /// Output video.
    output: PathBuf,

    /// Whether or not to overwrite existing outputs.
    #[arg(short, long)]
    overwrite: bool,

    /// Video codec to use during corruption.
    #[arg(short = 'v', long = "vcodec", default_value = "mpeg4")]
    video_codec: String,

    /// Audio codec to use during corruption.
    #[arg(short = 'a', long = "acodec", default_value = "pcm_mulaw")]
    audio_codec: String,

    /// Number of iterations.
    #[arg(short, long, default_value_t = 20)]
    iterations: u32,

    /// Repetition chunk size in bytes.
    #[arg(short = 's', long = "chunk-size", default_value_t = 5000)]
    chunk_size: u32,

    /// Minimum number of repetitions.
    #[arg(short = 'r', long = "min-repetitions", default_value_t = 10)]
    min_repetitions: u32,

    /// Maximum number of repetitions.
    #[arg(short = 'R', long = "max-repetitions", default_value_t = 20)]
    max_repetitions: u32,
}

fn main() -> ExitCode {
    let args = Args::parse();

    if !args.overwrite && args.output.is_file() {
        eprintln!(
            "Output file {} already exists (use -o to overwrite)",
            args.output.display()
        );
        return ExitCode::from(1);
    }

    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::from(1)
        }
    }
}

fn run(args: &Args) -> Result<(), vdcrpt::Error> {
    let mut video = Video::load_with_codecs(&args.input, &args.video_codec, &args.audio_codec)?;
    video.transform(|data| {
        repeat(
            data,
            args.iterations,
            args.chunk_size,
            args.min_repetitions,
            args.max_repetitions,
        )
    })?;
    video.save(&args.output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_original_cli() {
        let args = Args::try_parse_from(["vdcrpt-cli", "in.mp4", "out.mp4"]).unwrap();
        assert_eq!(args.input, PathBuf::from("in.mp4"));
        assert_eq!(args.output, PathBuf::from("out.mp4"));
        assert!(!args.overwrite);
        assert_eq!(args.video_codec, "mpeg4");
        assert_eq!(args.audio_codec, "pcm_mulaw");
        assert_eq!(args.iterations, 20);
        assert_eq!(args.chunk_size, 5000);
        assert_eq!(args.min_repetitions, 10);
        assert_eq!(args.max_repetitions, 20);
    }

    #[test]
    fn short_flags_include_uppercase_max_repetitions() {
        let args = Args::try_parse_from([
            "vdcrpt-cli",
            "in.mp4",
            "out.mp4",
            "-o",
            "-v",
            "h264",
            "-a",
            "mp3",
            "-i",
            "3",
            "-s",
            "4",
            "-r",
            "5",
            "-R",
            "6",
        ])
        .unwrap();
        assert!(args.overwrite);
        assert_eq!(args.video_codec, "h264");
        assert_eq!(args.audio_codec, "mp3");
        assert_eq!(args.iterations, 3);
        assert_eq!(args.chunk_size, 4);
        assert_eq!(args.min_repetitions, 5);
        assert_eq!(args.max_repetitions, 6);
    }

    #[test]
    fn long_max_repetitions_flag_is_accepted() {
        let args =
            Args::try_parse_from(["vdcrpt-cli", "in.mp4", "out.mp4", "--max-repetitions", "7"])
                .unwrap();
        assert_eq!(args.max_repetitions, 7);
    }
}
