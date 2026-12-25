use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use md5::{Digest, Md5};

use crate::Error;

/// A video stored as raw AVI bytes, ready to be corrupted and re-rendered.
#[derive(Debug, Clone)]
pub struct Video {
    data: Vec<u8>,
}

impl Video {
    fn new(data: Vec<u8>) -> Self {
        Self { data }
    }

    /// Loads an input video, converting it to raw AVI through FFmpeg.
    ///
    /// The converted file is cached in the system temp directory using the
    /// same MD5-based file name as the original .NET version.
    pub fn load(input_path: &Path) -> Result<Self, Error> {
        Self::load_with_codecs(input_path, "mpeg4", "pcm_mulaw")
    }

    /// Like [`Video::load`], with explicit FFmpeg video and audio codecs.
    pub fn load_with_codecs(
        input_path: &Path,
        video_codec: &str,
        audio_codec: &str,
    ) -> Result<Self, Error> {
        let cached_path = cached_file_path(input_path)?;

        if !cached_path.is_file() {
            let output = ffmpeg_command()
                .arg("-y")
                .arg("-i")
                .arg(input_path)
                .arg("-vcodec")
                .arg(video_codec)
                .arg("-acodec")
                .arg(audio_codec)
                .arg("-f")
                .arg("avi")
                .arg(&cached_path)
                .output()
                .map_err(|error| {
                    Error::FfmpegOperation(format!("could not start ffmpeg: {error}"))
                })?;

            if let Err(error) = check_ffmpeg_output(&output) {
                // Don't leave a partial cache file behind, or it would be reused on the next run.
                let _ = fs::remove_file(&cached_path);
                return Err(error);
            }
        }

        let data = fs::read(&cached_path).map_err(|error| {
            Error::Io(format!(
                "could not read cached video {}: {error}",
                cached_path.display()
            ))
        })?;
        Ok(Self::new(data))
    }

    /// Returns whether the converted AVI cache for `input_path` already exists.
    pub fn cache_exists(input_path: &Path) -> Result<bool, Error> {
        Ok(cached_file_path(input_path)?.is_file())
    }

    /// Size of the raw video data in bytes.
    pub fn size(&self) -> usize {
        self.data.len()
    }

    /// The raw video data.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Mutates the raw video data in place.
    pub fn transform<F>(&mut self, action: F) -> Result<(), Error>
    where
        F: FnOnce(&mut Vec<u8>) -> Result<(), Error>,
    {
        action(&mut self.data)
    }

    /// Re-renders the video to `output_path` using FFmpeg (`libx264` / `aac`).
    pub fn save(&self, output_path: &Path) -> Result<(), Error> {
        self.save_with_codecs(output_path, "libx264", "aac")
    }

    /// Like [`Video::save`], with explicit FFmpeg video and audio codecs.
    pub fn save_with_codecs(
        &self,
        output_path: &Path,
        video_codec: &str,
        audio_codec: &str,
    ) -> Result<(), Error> {
        let temp_path = write_temp_data(&self.data)?;

        let result = ffmpeg_command()
            .arg("-v")
            .arg("fatal")
            .arg("-y")
            .arg("-i")
            .arg(&temp_path)
            .arg("-map_metadata")
            .arg("-1")
            .arg("-fflags")
            .arg("+genpts")
            .arg("-vcodec")
            .arg(video_codec)
            .arg("-acodec")
            .arg(audio_codec)
            .arg(output_path)
            .output()
            .map_err(|error| Error::FfmpegOperation(format!("could not start ffmpeg: {error}")))
            .and_then(|output| check_ffmpeg_output(&output));

        let _ = fs::remove_file(&temp_path);
        result
    }
}

fn ffmpeg_program() -> OsString {
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            let name = if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            };
            let bundled = directory.join(name);
            if bundled.is_file() {
                return bundled.into_os_string();
            }
        }
    }
    OsString::from("ffmpeg")
}

fn ffmpeg_command() -> Command {
    let mut command = Command::new(ffmpeg_program());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn check_ffmpeg_output(output: &Output) -> Result<(), Error> {
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let message = if stderr.is_empty() {
        format!("ffmpeg exited with {}", output.status)
    } else {
        stderr
    };
    Err(Error::FfmpegProcess(message))
}

fn cached_file_path(input_path: &Path) -> Result<PathBuf, Error> {
    let mut file = File::open(input_path)
        .map_err(|error| Error::Io(format!("could not open {}: {error}", input_path.display())))?;

    let mut hasher = Md5::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            Error::Io(format!("could not read {}: {error}", input_path.display()))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    let hash = format_hash(&hasher.finalize());
    Ok(std::env::temp_dir().join(format!("{hash}.vdcrpt-data")))
}

/// Formats a digest the same way as .NET's `BitConverter.ToString`:
/// uppercase hex bytes separated by hyphens.
fn format_hash(digest: &[u8]) -> String {
    let mut hash = String::with_capacity(digest.len() * 3);
    for (index, byte) in digest.iter().enumerate() {
        if index > 0 {
            hash.push('-');
        }
        write!(&mut hash, "{byte:02X}").expect("writing to a String cannot fail");
    }
    hash
}

fn write_temp_data(data: &[u8]) -> Result<PathBuf, Error> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let directory = std::env::temp_dir();
    loop {
        let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!("vdcrpt-{}-{counter}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(data) {
                    let _ = fs::remove_file(&path);
                    return Err(Error::Io(format!(
                        "could not write temporary file: {error}"
                    )));
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(Error::Io(format!(
                    "could not create temporary file: {error}"
                )))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_hash_matches_dotnet_bit_converter() {
        let digest = Md5::digest(b"abc");
        assert_eq!(
            format_hash(&digest),
            "90-01-50-98-3C-D2-4F-B0-D6-96-3F-7D-28-E1-7F-72"
        );
    }

    #[test]
    fn format_hash_of_empty_input() {
        let digest = Md5::digest(b"");
        assert_eq!(
            format_hash(&digest),
            "D4-1D-8C-D9-8F-00-B2-04-E9-80-09-98-EC-F8-42-7E"
        );
    }

    #[test]
    fn cached_path_uses_md5_name_in_temp_dir() {
        let path = std::env::temp_dir().join(format!(
            "vdcrpt-test-{}-cache-input.bin",
            std::process::id()
        ));
        fs::write(&path, b"abc").unwrap();
        let cached = cached_file_path(&path).unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(cached.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(
            cached.file_name().unwrap().to_string_lossy(),
            "90-01-50-98-3C-D2-4F-B0-D6-96-3F-7D-28-E1-7F-72.vdcrpt-data"
        );
    }

    #[test]
    fn transform_passes_data_through() {
        let mut video = Video::new(vec![1, 2, 3]);
        video
            .transform(|data| {
                data.push(4);
                Ok(())
            })
            .unwrap();
        assert_eq!(video.data(), &[1, 2, 3, 4]);
        assert_eq!(video.size(), 4);
    }
}
