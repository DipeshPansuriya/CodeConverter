//! `--shots`: walks through the screens and saves each in light and dark, from
//! the window's own frames. Nothing is opened or started but the conversion,
//! which runs with no AI.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{ColorImage, ScreenshotCallback, ThemePreference, ViewportCommand};

use crate::app::{App, Screen, Sheet};

/// Long enough for a fade to end and a size to settle.
const SETTLE: Duration = Duration::from_millis(700);

pub struct Shots {
    folder: PathBuf,
    app_folder: Option<PathBuf>,
    step: usize,
    dark: bool,
    since: Instant,
    asked: bool,
    send: Sender<std::io::Result<()>>,
    done: Receiver<std::io::Result<()>>,
}

impl Shots {
    pub fn new(folder: PathBuf, app_folder: Option<PathBuf>) -> Self {
        let (send, done) = channel();
        Self {
            folder,
            app_folder,
            step: 0,
            dark: false,
            since: Instant::now(),
            asked: false,
            send,
            done,
        }
    }

    /// The name of the current picture; `None` while its screen is not there.
    fn ready(&self, app: &App) -> Option<&'static str> {
        let (name, there) = match self.step {
            0 => ("1-start", app.screen == Screen::Start),
            1 => ("2-found", app.screen == Screen::Found),
            2 => (
                "3-working",
                app.screen == Screen::Working && app.working.step >= 2,
            ),
            3 => ("4-result", app.screen == Screen::Result),
            4 => ("5-needs", app.screen == Screen::Needs),
            5 => ("6-code", matches!(app.sheet, Some(Sheet::Code { .. }))),
            6 => ("7-map", app.screen == Screen::Map && app.part.is_none()),
            7 => ("8-part", app.screen == Screen::Map && app.part.is_some()),
            _ => ("9-wrong", app.screen == Screen::Wrong),
        };
        there.then_some(name)
    }

    /// Moves on to the next screen.
    fn next(&mut self, app: &mut App, context: &egui::Context) {
        self.step += 1;
        match self.step {
            1 => {
                if let Some(folder) = &self.app_folder {
                    app.look(folder, context);
                }
            }
            2 => {
                app.local_ai = false;
                app.start(context);
            }
            4 => app.go(Screen::Needs),
            5 => {
                if let Some(left) = app.causes.first().and_then(|c| c.functions.first()) {
                    app.read_code(&left.clone());
                } else {
                    self.step += 1;
                    app.go(Screen::Map);
                }
            }
            6 => app.go(Screen::Map),
            7 => app.part = (!app.parts.is_empty()).then_some(0),
            8 => {
                let empty = self.folder.join("empty");
                if std::fs::create_dir_all(&empty).is_ok() {
                    app.look(&empty, context);
                }
            }
            9 => context.send_viewport_cmd(ViewportCommand::Close),
            _ => {}
        }
    }

    pub fn step(&mut self, app: &mut App, context: &egui::Context) {
        context.request_repaint_after(Duration::from_millis(100));
        if let Ok(saved) = self.done.try_recv() {
            if let Err(e) = saved {
                eprintln!("a picture could not be saved: {e}");
            }
            self.asked = false;
            self.since = Instant::now();
            if self.dark {
                self.dark = false;
                self.next(app, context);
            } else {
                self.dark = true;
            }
        }
        context.set_theme(if self.dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        });
        // A short run can be over before its picture: go on without it.
        if self.step == 2 && app.screen == Screen::Result {
            self.dark = false;
            self.step = 3;
        }
        let Some(name) = self.ready(app) else {
            self.since = Instant::now();
            return;
        };
        // While a run goes on, the picture is taken at once.
        let wait = if self.step == 2 { SETTLE / 2 } else { SETTLE };
        if self.asked || self.since.elapsed() < wait {
            return;
        }
        self.asked = true;
        let theme = if self.dark { "dark" } else { "light" };
        let path = self.folder.join(format!("{name}-{theme}.bmp"));
        let send = self.send.clone();
        let wake = context.clone();
        context.send_viewport_cmd(ViewportCommand::Screenshot(ScreenshotCallback::new(
            move |image| {
                let _ = send.send(std::fs::write(path, bmp(&image)));
                wake.request_repaint();
            },
        )));
    }
}

/// A 24-bit bitmap, which every picture tool reads.
fn bmp(image: &ColorImage) -> Vec<u8> {
    let [width, height] = image.resolution();
    let row = (width * 3).div_ceil(4) * 4;
    let size = 54 + row * height;
    let mut out = Vec::with_capacity(size);
    out.extend(b"BM");
    let word = |out: &mut Vec<u8>, v: usize| out.extend((v as u32).to_le_bytes());
    for v in [size, 0, 54, 40, width, height] {
        word(&mut out, v);
    }
    out.extend([1, 0, 24, 0]);
    for v in [0, row * height, 2835, 2835, 0, 0] {
        word(&mut out, v);
    }
    for line in (0..height).rev() {
        let start = out.len();
        for pixel in &image.pixels()[line * width..(line + 1) * width] {
            out.extend([pixel.b(), pixel.g(), pixel.r()]);
        }
        out.resize(start + row, 0);
    }
    out
}
