#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui::{self, Color32, RichText};
use vdcrpt::{repeat, Error, Video};

const APP_NAME: &str = "vdcrpt";
const ITCH_URL: &str = "https://branchpanic.itch.io/vdcrpt";
const GITHUB_URL: &str = "https://github.com/branchpanic/vdcrpt";
const DEFAULT_PROGRESS_MESSAGE: &str = "Ready!";
const MAX_VALUE: u32 = i32::MAX as u32;

struct Preset {
    name: &'static str,
    burst_size: u32,
    iterations: u32,
    use_length_range: bool,
    min_burst_length: u32,
    max_burst_length: u32,
}

const PRESETS: [Preset; 7] = [
    Preset {
        name: "Melting Chaos",
        burst_size: 3000,
        iterations: 400,
        use_length_range: false,
        min_burst_length: 8,
        max_burst_length: 8,
    },
    Preset {
        name: "Jittery",
        burst_size: 20000,
        iterations: 200,
        use_length_range: true,
        min_burst_length: 1,
        max_burst_length: 8,
    },
    Preset {
        name: "Source Engine",
        burst_size: 45000,
        iterations: 60,
        use_length_range: true,
        min_burst_length: 2,
        max_burst_length: 6,
    },
    Preset {
        name: "Subtle",
        burst_size: 200,
        iterations: 60,
        use_length_range: false,
        min_burst_length: 2,
        max_burst_length: 2,
    },
    Preset {
        name: "Many Artifacts",
        burst_size: 500,
        iterations: 2000,
        use_length_range: false,
        min_burst_length: 3,
        max_burst_length: 3,
    },
    Preset {
        name: "Trash (unstable, breaks audio)",
        burst_size: 1,
        iterations: 10000,
        use_length_range: false,
        min_burst_length: 1,
        max_burst_length: 1,
    },
    Preset {
        name: "Legacy",
        burst_size: 1000,
        iterations: 50,
        use_length_range: true,
        min_burst_length: 10,
        max_burst_length: 90,
    },
];

enum WorkerMessage {
    Progress(u8, &'static str),
    Finished(Result<(), Error>),
}

struct VdcrptApp {
    input_path: String,
    current_preset: usize,
    burst_size: u32,
    iterations: u32,
    min_trail_length: u32,
    max_trail_length: u32,
    use_trail_length_range: bool,
    open_when_complete: bool,
    ask_for_filename: bool,
    output_path: String,
    progress_amount: u32,
    progress_message: String,
    busy: bool,
    worker: Option<Receiver<WorkerMessage>>,
}

impl VdcrptApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);

        let mut app = Self {
            input_path: String::new(),
            current_preset: 0,
            burst_size: 5000,
            iterations: 5,
            min_trail_length: 10,
            max_trail_length: 20,
            use_trail_length_range: false,
            open_when_complete: false,
            ask_for_filename: true,
            output_path: String::new(),
            progress_amount: 0,
            progress_message: DEFAULT_PROGRESS_MESSAGE.to_string(),
            busy: false,
            worker: None,
        };
        app.apply_preset(0);
        app
    }

    fn apply_preset(&mut self, index: usize) {
        let preset = &PRESETS[index];
        self.burst_size = preset.burst_size.max(1);
        self.min_trail_length = preset.min_burst_length.max(1);
        if self.max_trail_length < self.min_trail_length {
            self.max_trail_length = self.min_trail_length;
        }
        self.use_trail_length_range = preset.use_length_range;
        if preset.use_length_range {
            self.max_trail_length = preset.max_burst_length.max(self.min_trail_length);
        }
        self.iterations = preset.iterations.max(1);
    }

    fn poll_worker(&mut self) {
        let mut finished = None;
        let mut disconnected = false;

        if let Some(receiver) = &self.worker {
            loop {
                match receiver.try_recv() {
                    Ok(WorkerMessage::Progress(amount, message)) => {
                        self.progress_amount = u32::from(amount);
                        self.progress_message = message.to_string();
                    }
                    Ok(WorkerMessage::Finished(result)) => {
                        finished = Some(result);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }

        if let Some(result) = finished {
            self.worker = None;
            self.busy = false;
            self.progress_amount = 0;
            match result {
                Ok(()) => {
                    self.progress_message = format!("Done! Saved at {}.", self.output_path);
                    if self.open_when_complete {
                        let _ = open::that(&self.output_path);
                    }
                }
                Err(error) => {
                    self.progress_message = describe_error(&error);
                }
            }
        } else if disconnected {
            self.worker = None;
            self.busy = false;
            self.progress_amount = 0;
            self.progress_message =
                "An unexpected error occurred: the background worker stopped unexpectedly."
                    .to_string();
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        });
        if let Some(path) = dropped {
            self.input_path = path.display().to_string();
        }
    }

    fn open_file_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_directory(".")
            .add_filter("Common Video Files", &["mp4", "avi", "mkv", "mov", "gif"])
            .add_filter("All Files", &["*"])
            .pick_file();
        if let Some(path) = picked {
            self.input_path = path.display().to_string();
        }
    }

    fn start_corrupting(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        if !Path::new(&self.input_path).is_file() {
            return;
        }

        if !self.ask_for_filename || self.output_path.is_empty() {
            self.output_path = generate_output_path(&self.input_path);
        }

        if self.ask_for_filename {
            let output = Path::new(&self.output_path);
            let directory = output
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let file_name = output
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "output.mp4".to_string());

            let chosen = rfd::FileDialog::new()
                .set_directory(directory)
                .set_file_name(&file_name)
                .add_filter("MP4 video", &["mp4"])
                .save_file();

            let Some(mut chosen) = chosen else {
                self.progress_message = DEFAULT_PROGRESS_MESSAGE.to_string();
                return;
            };
            if chosen.extension().is_none() {
                chosen.set_extension("mp4");
            }
            self.output_path = chosen.display().to_string();
        }

        let input_path = PathBuf::from(&self.input_path);
        let output_path = PathBuf::from(&self.output_path);
        let iterations = self.iterations.max(1);
        let burst_size = self.burst_size.max(1);
        let min_length = self.min_trail_length.max(1);
        let max_length = if self.use_trail_length_range {
            self.max_trail_length.max(1)
        } else {
            min_length
        };

        let (sender, receiver) = mpsc::channel();
        let repaint_ctx = ctx.clone();
        thread::spawn(move || {
            let report = |message: WorkerMessage| {
                let _ = sender.send(message);
                repaint_ctx.request_repaint();
            };

            report(WorkerMessage::Progress(25, "Loading video..."));
            let result = (|| -> Result<(), Error> {
                let mut video = Video::load(&input_path)?;

                report(WorkerMessage::Progress(50, "Corrupting data..."));
                video.transform(|data| {
                    repeat(data, iterations, burst_size, min_length, max_length)
                })?;

                report(WorkerMessage::Progress(75, "Rendering corrupted video..."));
                video.save(&output_path)?;

                report(WorkerMessage::Progress(100, "Finishing up..."));
                Ok(())
            })();
            report(WorkerMessage::Finished(result));
        });

        self.worker = Some(receiver);
        self.busy = true;
        self.progress_amount = 0;
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Open..."))
                    .clicked()
                {
                    ui.close();
                    self.open_file_dialog();
                }
                ui.separator();
                if ui.button("Exit").clicked() {
                    ui.close();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Open itch.io Page...").clicked() {
                    ui.close();
                    let _ = open::that(ITCH_URL);
                }
                if ui.button("Open GitHub Page...").clicked() {
                    ui.close();
                    let _ = open::that(GITHUB_URL);
                }
            });
        });
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.header(ui);
                ui.add_space(8.0);

                let available = ui.available_width();
                let column_width = (available - 32.0).clamp(0.0, 480.0);
                let side_padding = ((available - column_width) * 0.5).max(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(side_padding);
                    ui.vertical(|ui| {
                        ui.set_width(column_width);
                        ui.add_space(8.0);
                        self.controls(ui);
                        ui.add_space(16.0);
                    });
                });
            });
    }

    fn header(&self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(Color32::from_rgb(0x22, 0x22, 0x22))
            .inner_margin(20)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new(APP_NAME).size(24.0));
                    ui.label(version_text());
                });
            });
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy;
        let can_start = !busy && Path::new(&self.input_path).is_file();
        let can_open_result = !busy && Path::new(&self.output_path).is_file();
        let ctx = ui.ctx().clone();
        let mut start_clicked = false;
        let mut open_result_clicked = false;

        ui.spacing_mut().item_spacing.y = 4.0;

        ui.add_enabled_ui(!busy, |ui| {
            // Video
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label("Video");
                ui.horizontal(|ui| {
                    let open_button = egui::Button::new("Open...").min_size(egui::vec2(64.0, 26.0));
                    if ui.add(open_button).clicked() {
                        self.open_file_dialog();
                    }
                    let width = ui.available_width();
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input_path)
                            .hint_text("Open or drop a video file here")
                            .desired_width(width),
                    );
                });
                if !self.input_path.is_empty() && !Path::new(&self.input_path).is_file() {
                    ui.label(
                        RichText::new("File does not exist.")
                            .color(ui.visuals().error_fg_color)
                            .small(),
                    );
                }
            });

            ui.add_space(8.0);

            // Preset
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label("Preset");
                let previous_preset = self.current_preset;
                egui::ComboBox::from_id_salt("preset")
                    .width(ui.available_width())
                    .selected_text(PRESETS[self.current_preset].name)
                    .show_ui(ui, |ui| {
                        for (index, preset) in PRESETS.iter().enumerate() {
                            if ui
                                .selectable_label(self.current_preset == index, preset.name)
                                .clicked()
                            {
                                self.current_preset = index;
                                ui.close();
                            }
                        }
                    });
                if self.current_preset != previous_preset {
                    self.apply_preset(self.current_preset);
                }
            });

            ui.add_space(8.0);

            // Corruption parameters
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label("Burst Size");
                    ui.add_sized(
                        [ui.available_width(), 24.0],
                        egui::DragValue::new(&mut self.burst_size)
                            .speed(1.0)
                            .range(1..=MAX_VALUE),
                    );
                });

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label("Burst Length");
                    let previous_min = self.min_trail_length;
                    let previous_max = self.max_trail_length;

                    if self.use_trail_length_range {
                        ui.horizontal(|ui| {
                            let dash_width = 8.0;
                            let spacing = ui.spacing().item_spacing.x;
                            let field_width = ((ui.available_width() - dash_width - spacing * 2.0)
                                / 2.0)
                                .max(20.0);
                            ui.add_sized(
                                [field_width, 24.0],
                                egui::DragValue::new(&mut self.min_trail_length)
                                    .speed(1.0)
                                    .range(1..=MAX_VALUE),
                            );
                            ui.label("-");
                            ui.add_sized(
                                [field_width, 24.0],
                                egui::DragValue::new(&mut self.max_trail_length)
                                    .speed(1.0)
                                    .range(1..=MAX_VALUE),
                            );
                        });
                    } else {
                        ui.add_sized(
                            [ui.available_width(), 24.0],
                            egui::DragValue::new(&mut self.min_trail_length)
                                .speed(1.0)
                                .range(1..=MAX_VALUE),
                        );
                    }

                    // Keep the range ordered, mirroring the original view model setters.
                    if self.min_trail_length != previous_min
                        && self.max_trail_length < self.min_trail_length
                    {
                        self.max_trail_length = self.min_trail_length;
                    } else if self.max_trail_length != previous_max
                        && self.min_trail_length > self.max_trail_length
                    {
                        self.min_trail_length = self.max_trail_length;
                    }

                    ui.checkbox(&mut self.use_trail_length_range, "Randomize");
                });

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label("Iterations");
                    ui.add_sized(
                        [ui.available_width(), 24.0],
                        egui::DragValue::new(&mut self.iterations)
                            .speed(1.0)
                            .range(1..=MAX_VALUE),
                    );
                });
            });

            ui.add_space(8.0);

            // Output options
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.checkbox(&mut self.open_when_complete, "Open video when done");
                ui.checkbox(&mut self.ask_for_filename, "Ask where to save every time");
            });

            ui.add_space(8.0);

            // Actions
            ui.horizontal(|ui| {
                let spacing = ui.spacing().item_spacing.x;
                let open_width = 96.0;
                let corrupt_width = (ui.available_width() - open_width - spacing).max(60.0);
                let accent = ui.visuals().selection.bg_fill;

                let corrupt_button =
                    egui::Button::new(RichText::new("Corrupt").color(Color32::WHITE))
                        .fill(accent)
                        .min_size(egui::vec2(corrupt_width, 28.0));
                if ui.add_enabled(can_start, corrupt_button).clicked() {
                    start_clicked = true;
                }

                let open_button =
                    egui::Button::new("Open Result").min_size(egui::vec2(open_width, 28.0));
                if ui.add_enabled(can_open_result, open_button).clicked() {
                    open_result_clicked = true;
                }
            });
        });

        if start_clicked {
            self.start_corrupting(&ctx);
        }
        if open_result_clicked && Path::new(&self.output_path).is_file() {
            let _ = open::that(&self.output_path);
        }

        ui.add_space(8.0);
        ui.add(
            egui::ProgressBar::new(self.progress_amount as f32 / 100.0)
                .desired_width(f32::INFINITY)
                .desired_height(5.0),
        );
        ui.add_space(8.0);
        let mut message_job = egui::text::LayoutJob::simple(
            self.progress_message.clone(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
            ui.available_width(),
        );
        message_job.wrap.break_anywhere = true;
        ui.add(egui::Label::new(message_job).wrap());
    }
}

impl eframe::App for VdcrptApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_worker();
        self.handle_dropped_files(ui.ctx());

        egui::Panel::top("menu_bar").show(ui, |ui| {
            self.menu_bar(ui);
        });

        let panel_fill = ui.visuals().panel_fill;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(panel_fill))
            .show(ui, |ui| {
                self.central(ui);
            });
    }
}

fn describe_error(error: &Error) -> String {
    match error {
        Error::FfmpegProcess(_) => {
            "The video failed to render. Try again or lower the settings.".to_string()
        }
        Error::FfmpegOperation(message) => format!(
            "FFmpeg did not behave as expected. Redownload vdcrpt or file a bug report if the error persists: {message}"
        ),
        other => format!("An unexpected error occurred: {other}"),
    }
}

fn generate_output_path(input_path: &str) -> String {
    let input = Path::new(input_path);
    let parent = input.parent().unwrap_or_else(|| Path::new(""));
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();

    for increment in 0u64.. {
        let candidate = parent.join(format!("{stem}_vdcrpt_{increment:02}.mp4"));
        if !candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    unreachable!("the increment counter cannot wrap")
}

fn format_version(version: &str) -> String {
    let mut parts = version.split('.');
    let mut next = || {
        parts
            .next()
            .and_then(|part| part.parse::<u32>().ok())
            .unwrap_or(0)
    };
    let major = next();
    let minor = next();
    let patch = next();
    format!("{major:02}.{minor:02}.{patch:02}")
}

fn version_text() -> String {
    let version = format_version(env!("CARGO_PKG_VERSION"));
    if cfg!(debug_assertions) {
        format!("Version {version} (DEBUG)")
    } else {
        format!("Version {version}")
    }
}

fn load_icon() -> Option<egui::IconData> {
    let png = include_bytes!("../../resources/vdcrpt.AppDir/vdcrpt.png");
    eframe::icon_data::from_png_bytes(png).ok()
}

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([560.0, 700.0])
        .with_min_inner_size([350.0, 500.0])
        .with_title(APP_NAME);
    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(VdcrptApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_ffmpeg_process_errors_like_original() {
        assert_eq!(
            describe_error(&Error::FfmpegProcess("boom".into())),
            "The video failed to render. Try again or lower the settings."
        );
    }

    #[test]
    fn describes_ffmpeg_operation_errors_like_original() {
        assert_eq!(
            describe_error(&Error::FfmpegOperation("missing".into())),
            "FFmpeg did not behave as expected. Redownload vdcrpt or file a bug report if the error persists: missing"
        );
    }

    #[test]
    fn describes_other_errors_as_unexpected() {
        assert_eq!(
            describe_error(&Error::InvalidInput("bad settings".into())),
            "An unexpected error occurred: bad settings"
        );
        assert_eq!(
            describe_error(&Error::Io("disk full".into())),
            "An unexpected error occurred: disk full"
        );
    }

    #[test]
    fn output_paths_increment_until_free() {
        let directory =
            std::env::temp_dir().join(format!("vdcrpt-gui-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let input = directory.join("clip.mp4");
        std::fs::write(&input, b"x").unwrap();

        let first = generate_output_path(&input.to_string_lossy());
        assert_eq!(
            Path::new(&first).file_name().unwrap().to_string_lossy(),
            "clip_vdcrpt_00.mp4"
        );
        std::fs::write(&first, b"x").unwrap();
        let second = generate_output_path(&input.to_string_lossy());
        assert_eq!(
            Path::new(&second).file_name().unwrap().to_string_lossy(),
            "clip_vdcrpt_01.mp4"
        );

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn version_is_zero_padded_like_assembly_version() {
        assert_eq!(format_version("22.9.1"), "22.09.01");
        assert_eq!(format_version(env!("CARGO_PKG_VERSION")), "22.09.01");
    }

    #[test]
    fn presets_match_original_values() {
        let names: Vec<_> = PRESETS.iter().map(|preset| preset.name).collect();
        assert_eq!(
            names,
            [
                "Melting Chaos",
                "Jittery",
                "Source Engine",
                "Subtle",
                "Many Artifacts",
                "Trash (unstable, breaks audio)",
                "Legacy",
            ]
        );
        assert_eq!(
            (
                PRESETS[6].burst_size,
                PRESETS[6].min_burst_length,
                PRESETS[6].max_burst_length,
                PRESETS[6].iterations
            ),
            (1000, 10, 90, 50)
        );
        assert!(PRESETS[6].use_length_range);
    }
}
