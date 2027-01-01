//! Every screen, light, dark and small.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::app::{Screen, Sheet};
use crate::ui_tests::{
    SIZES, Seen, after_a_run, at_found, fails_with_secrets, listens, made_up_app, shared_report,
    wait,
};

/// The mini fixture converted with no AI, so that the pictures are of a real run.
fn converted(seen: &mut Seen, source: &Path, out: &Path) {
    seen.app.look(source, &seen.context);
    wait(seen, |app| app.screen == Screen::Found);
    seen.app.out = out.to_owned();
    seen.app.local_ai = false;
    seen.app.start(&seen.context);
}

#[test]
#[ignore = "writes pictures; builds the converted fixture"]
fn pictures() {
    let to = PathBuf::from(std::env::var_os("CONV_PICTURES").expect("CONV_PICTURES"));
    std::fs::create_dir_all(&to).unwrap();
    let work = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/csharp/mini");
    let out = work.path().canonicalize().unwrap().join("mini-rs");

    for (size, small) in [(SIZES[0], ""), (SIZES[1], "small-")] {
        for (theme, dark) in [(egui::Theme::Light, "light"), (egui::Theme::Dark, "dark")] {
            let shot = |seen: &mut Seen, name: &str| {
                seen.context.set_theme(theme);
                std::thread::sleep(Duration::from_millis(20));
                seen.settle();
                seen.save(&to.join(format!("{small}{name}-{dark}.bmp")));
            };
            let mut seen = Seen::new(size);
            shot(&mut seen, "1-start");
            converted(&mut seen, &source, &out);
            // The working screen, before the run can end.
            seen.app.working.step = 2;
            shot(&mut seen, "3-working");
            wait(&mut seen, |app| app.screen == Screen::Result);
            seen.app.home = Some(out.parent().unwrap().to_owned());
            shot(&mut seen, "4-result");
            seen.app.go(Screen::Needs);
            shot(&mut seen, "5-needs");
            let first = seen.app.causes[0].functions[0].clone();
            seen.app.read_code(&first);
            shot(&mut seen, "6-code");
            seen.app.go(Screen::Map);
            shot(&mut seen, "7-map");
            seen.app.part = Some(0);
            shot(&mut seen, "8-part");
            seen.app.runner = listens;
            seen.app.go(Screen::Result);
            seen.app.run_app(&seen.context);
            wait(&mut seen, |app| app.address().is_some());
            shot(&mut seen, "10-running");
            seen.app.stop_running();

            let mut seen = at_found(size);
            shot(&mut seen, "2-found");
            seen.app.choosing = true;
            shot(&mut seen, "2-found-change");
            seen.app.sheet = Some(Sheet::Help);
            shot(&mut seen, "11-help");
            seen.app.sheet = None;
            seen.app.look(Path::new("/no/such/folder"), &seen.context);
            shot(&mut seen, "9-wrong");
            let mut seen = after_a_run(size, true);
            shot(&mut seen, "4-result-no-model");

            let (_tmp, app) = made_up_app();
            let mut seen = Seen::new(size);
            seen.app.home = Some(app.clone());
            seen.app.look(&app, &seen.context);
            shot(&mut seen, "12-ask");
            let mut seen = after_a_run(size, false);
            seen.app.found.as_mut().unwrap().source = app;
            seen.app.show_report(shared_report());
            shot(&mut seen, "4-result-warnings");
            seen.app.sheet = Some(Sheet::Share);
            shot(&mut seen, "13-share");
            seen.app.sheet = None;
            seen.app.runner = fails_with_secrets;
            seen.app.run_app(&seen.context);
            wait(&mut seen, |app| app.run_failed.is_some());
            shot(&mut seen, "14-failed");
            seen.app.show_details();
            shot(&mut seen, "15-details");
        }
    }
}
