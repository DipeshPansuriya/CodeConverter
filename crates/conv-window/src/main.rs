//! `codeconverter-window`: the tool in a window of its own. No browser and no
//! server: the window calls the pipeline in this process.

mod app;
mod details;
mod hide;
mod list;
mod logic;
mod shots;
mod side;
mod theme;
#[cfg(test)]
mod ui_tests;
mod view;
mod work;

use std::path::PathBuf;
use std::process::ExitCode;

use app::App;

struct Window {
    app: App,
    shots: Option<shots::Shots>,
    /// A folder named on the command line, looked at once.
    open: Option<PathBuf>,
}

impl eframe::App for Window {
    fn logic(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        self.app.receive();
        self.app.watch_running();
        if let Some(folder) = self.open.take() {
            self.app.look(&folder, context);
        }
        let dropped = context.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(folder) = dropped {
            self.app.look(&folder, context);
        }
        if let Some(shots) = &mut self.shots {
            shots.step(&mut self.app, context);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        view::show(&mut self.app, ui);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.app.close();
    }
}

const USAGE: &str = "usage: codeconverter-window [FOLDER]
       codeconverter-window --shots PICTURES [--size WIDTHxHEIGHT] [FOLDER]";

fn main() -> ExitCode {
    let mut open = None;
    let mut pictures = None;
    let mut size = [1000.0, 700.0];
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--shots") => pictures = args.next().map(PathBuf::from),
            Some("--size") => {
                let text = args.next().unwrap_or_default();
                let parsed = text
                    .to_string_lossy()
                    .split_once('x')
                    .and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?]));
                let Some(parsed) = parsed else {
                    eprintln!("{USAGE}");
                    return ExitCode::FAILURE;
                };
                size = parsed;
            }
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => open = Some(PathBuf::from(arg)),
        }
    }
    let pictures_wanted = pictures.is_none();
    let Some(fonts) = theme::fonts() else {
        eprintln!("No font of this computer could be read, so no text can be drawn.");
        return ExitCode::FAILURE;
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CodeConverter")
            .with_inner_size(size)
            .with_min_inner_size([560.0, 440.0]),
        ..Default::default()
    };
    let ran = eframe::run_native(
        "CodeConverter",
        options,
        Box::new(move |creation| {
            creation.egui_ctx.set_fonts(fonts);
            theme::style(&creation.egui_ctx);
            Ok(Box::new(Window {
                app: App::new(),
                shots: pictures.map(|to| shots::Shots::new(to, open.clone())),
                // With pictures, the walk itself opens the folder.
                open: open.filter(|_| pictures_wanted),
            }))
        }),
    );
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("The window could not be opened: {e}");
            ExitCode::FAILURE
        }
    }
}
