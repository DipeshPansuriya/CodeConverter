//! The window used as a person uses it: made-up keys and drops in, the screen
//! reader's tree out. No window is opened and no picker or program is started.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use conv_backend::csharp::CSharp;
use conv_core::convert::Converter;
use conv_core::graph_view::Part;
use conv_core::model::{Report, SourceFile};
use egui::accesskit::{Node, NodeId, Role};
use egui::{Event, Key, Modifiers, Pos2, Rect};
use serde_json::json;

use crate::app::{App, Screen, Sheet};
use crate::work::Found;
use crate::{logic, theme, view};

mod pictures;

static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Seen {
    app: App,
    context: egui::Context,
    size: [f32; 2],
    time: f64,
    nodes: HashMap<NodeId, Node>,
    focus: NodeId,
    last: Option<egui::FullOutput>,
    textures: pictures::Textures,
}

fn open_nothing(what: &OsStr) -> std::io::Result<()> {
    OPENED
        .lock()
        .unwrap()
        .push(what.to_string_lossy().into_owned());
    Ok(())
}

impl Seen {
    fn new(size: [f32; 2]) -> Self {
        let context = egui::Context::default();
        context.set_fonts(theme::fonts().expect("a font of this computer"));
        theme::style(&context);
        context.enable_accesskit();
        context.set_theme(egui::ThemePreference::Light);
        let mut app = App::new();
        app.recent.clear();
        app.home = Some("/home/me".into());
        app.pick = |_| None;
        app.opener = open_nothing;
        let mut seen = Self {
            app,
            context,
            size,
            time: 0.0,
            nodes: HashMap::new(),
            focus: NodeId(0),
            last: None,
            textures: pictures::Textures::default(),
        };
        seen.settle();
        seen
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.4;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size.into())),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        self.app.receive();
        self.app.watch_running();
        let app = &mut self.app;
        let mut out = self.context.run_ui(input, |ui| view::show(app, ui));
        self.textures.take(&mut out);
        if let Some(tree) = out.platform_output.accesskit_update.take() {
            self.nodes = tree.nodes.into_iter().collect();
            self.focus = tree.focus;
        }
        self.last = Some(out);
    }

    /// Frames until sizes that are measured in one frame are used.
    fn settle(&mut self) {
        for _ in 0..5 {
            self.frame(Vec::new());
        }
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
        self.settle();
    }

    fn name(node: &Node) -> String {
        node.label()
            .or_else(|| node.value())
            .unwrap_or_default()
            .replace('\u{200b}', "")
    }

    /// Everything a screen reader can read, one line each.
    fn text(&self) -> String {
        let mut all: Vec<String> = self.nodes.values().map(Self::name).collect();
        all.sort();
        all.join("\n")
    }

    fn focused(&self) -> Option<(String, Rect)> {
        let node = self.nodes.get(&self.focus)?;
        if node.role() == Role::Window {
            return None;
        }
        let b = node.bounds()?;
        let rect = Rect::from_min_max(
            egui::pos2(b.x0 as f32, b.y0 as f32),
            egui::pos2(b.x1 as f32, b.y1 as f32),
        );
        Some((Self::name(node), rect))
    }

    /// Tabs until the focus comes round; each control must be in view.
    fn tab_round(&mut self) -> Vec<String> {
        let window = Rect::from_min_size(Pos2::ZERO, self.size.into());
        let mut reached: Vec<String> = Vec::new();
        let mut first = None;
        for _ in 0..80 {
            self.press(Key::Tab, Modifiers::NONE);
            let Some((name, rect)) = self.focused() else {
                continue;
            };
            if first.is_none() {
                first = Some(self.focus);
            } else if first == Some(self.focus) {
                break;
            }
            assert!(
                window.expand(1.0).contains_rect(rect),
                "{name} has the focus out of view at {rect:?}, {:?}: {reached:?}",
                self.app.screen
            );
            reached.push(name);
        }
        reached
    }

    fn reaches(&mut self, wanted: &[&str]) {
        let reached = self.tab_round();
        for wanted in wanted {
            assert!(
                reached.iter().any(|r| r.contains(wanted)),
                "Tab never reaches {wanted:?} on {:?}: {reached:?}",
                self.app.screen
            );
        }
    }

    /// Presses a control with the keyboard, as its name starts.
    fn enter(&mut self, wanted: &str) {
        for _ in 0..80 {
            self.press(Key::Tab, Modifiers::NONE);
            if self.focused().is_some_and(|f| f.0.starts_with(wanted)) {
                self.press(Key::Enter, Modifiers::NONE);
                return;
            }
        }
        panic!("no control {wanted:?} on {:?}", self.app.screen);
    }

    fn says(&self, wanted: &str) {
        let text = self.text();
        assert!(
            text.contains(wanted),
            "{wanted:?} is not on {:?}:\n{text}",
            self.app.screen
        );
    }

    /// Some node with this text is wholly inside the window.
    fn in_view(&self, wanted: &str) {
        let window = Rect::from_min_size(Pos2::ZERO, self.size.into());
        let found = self.nodes.values().any(|n| {
            Self::name(n) == wanted
                && n.bounds().is_some_and(|b| {
                    window.contains(egui::pos2(b.x0 as f32, b.y0 as f32))
                        && window.contains(egui::pos2(b.x1 as f32, b.y1 as f32))
                })
        });
        assert!(found, "{wanted:?} is out of view on {:?}", self.app.screen);
    }

    /// The named control is wholly inside the window, without scrolling.
    fn in_sight(&self, wanted: &str) {
        let window = Rect::from_min_size(Pos2::ZERO, self.size.into());
        let found = self.nodes.values().any(|n| {
            n.role() == Role::Button
                && Self::name(n) == wanted
                && n.bounds().is_some_and(|b| {
                    window.contains(egui::pos2(b.x0 as f32, b.y0 as f32))
                        && window.contains(egui::pos2(b.x1 as f32, b.y1 as f32))
                })
        });
        assert!(found, "{wanted:?} is out of sight on {:?}", self.app.screen);
    }
}

fn report(model_down: bool) -> Report {
    let function = |name: &str, status: &str, codes: &[&str]| {
        json!({"symbol": format!("A.cs::Shop.Orders.{name}"), "source_path": "A.cs",
               "output_path": "src/a.rs", "status": status, "checked": true,
               "codes": codes, "llm_model": null})
    };
    let mut functions = vec![
        function("Ping", "converted", &[]),
        function("List", "needs_review", &[]),
        function("Total", "needs_review", &[]),
        function("Name", "manual", &["BE-D001"]),
    ];
    functions.extend((0..4).map(|n| function(&format!("Save{n}"), "manual", &["BE-X002"])));
    functions.extend((0..2).map(|n| function(&format!("Sign{n}"), "manual", &["BE-X010"])));
    let diagnostics = if model_down {
        json!([{"severity": "warning",
                "message": "No local model answered, so some functions are stubs."}])
    } else {
        json!([])
    };
    let route = |path: &str, open: bool| json!({"verb": "GET", "path": path, "file": "A.cs", "line": 1, "open": open, "why": ""});
    let mut report = json!({
        "tool_version": "0", "converter": "backend-csharp", "failed": false,
        "files": [{"path": "A.cs", "outputs": [], "status": "manual", "checked": true,
                   "functions": functions, "diagnostics": []}],
        "skipped": [], "diagnostics": [], "check": "passed",
        "routes": [route("/api/Products/ping", true), route("/api/Orders", false)]
    });
    report["diagnostics"] = diagnostics;
    if let Some(d) = report["diagnostics"].get_mut(0) {
        d["code"] = serde_json::Value::Null;
    }
    serde_json::from_value(report).unwrap()
}

fn found() -> Found {
    Found {
        source: "/home/me/code/shop".into(),
        routes: 2,
        tables: 1,
        functions: 10,
        files: 3,
    }
}

fn parts() -> Vec<Part> {
    let part = |name: &str, functions, uses| Part {
        name: name.into(),
        functions,
        converted: 1.min(functions),
        review: 2.min(functions.saturating_sub(1)),
        manual: functions.saturating_sub(3),
        uses,
    };
    vec![
        part("src/Web", 6, vec![1]),
        part("src/ApplicationCore", 3, vec![]),
        part("(top folder)", 0, vec![]),
    ]
}

/// A window that shows the result of a made-up run.
fn after_a_run(size: [f32; 2], model_down: bool) -> Seen {
    let mut seen = Seen::new(size);
    seen.app.found = Some(found());
    seen.app.out = "/home/me/code/shop-rs".into();
    seen.app.parts = parts();
    seen.app.show_report(report(model_down));
    seen.settle();
    seen
}

fn at_found(size: [f32; 2]) -> Seen {
    let mut seen = Seen::new(size);
    seen.app.found = Some(found());
    seen.app.out = "/home/me/code/shop-rs".into();
    seen.app.go(Screen::Found);
    seen.settle();
    seen
}

const SIZES: [[f32; 2]; 2] = [[1000.0, 700.0], [600.0, 480.0]];

#[test]
fn the_keyboard_reaches_every_control_of_every_screen_and_shows_it() {
    for size in SIZES {
        let mut seen = Seen::new(size);
        seen.reaches(&["Choose folder", "Look", "Help", "Dark"]);
        seen.app.go(Screen::Wrong);
        seen.settle();
        seen.reaches(&["Choose another folder", "Look", "CodeConverter"]);

        let mut seen = at_found(size);
        seen.reaches(&["Start", "Change", "CodeConverter", "Help"]);
        seen.enter("Change");
        seen.reaches(&[
            "AI on this computer",
            "No AI",
            "Choose another place",
            "Done",
        ]);

        seen.app.go(Screen::Working);
        seen.settle();
        seen.reaches(&["Stop", "Help"]);

        let mut seen = after_a_run(size, false);
        seen.reaches(&[
            "Run the app",
            "See what needs you",
            "Map of your app",
            "Open the report",
            "Open the folder",
            "Convert again",
        ]);
        seen.enter("See what needs you");
        assert_eq!(seen.app.screen, Screen::Needs);
        seen.reaches(&[
            "Read one side by side",
            "Show all names",
            "Who may call it",
            "Written, please check",
            "Back to the result",
            "Open the report",
        ]);
        seen.enter("Show all names");
        seen.reaches(&["Orders.Save0", "Orders.Save3", "Close"]);
        seen.press(Key::Escape, Modifiers::NONE);
        seen.press(Key::Escape, Modifiers::NONE);
        assert_eq!(seen.app.screen, Screen::Result);
        seen.enter("Map of your app");
        seen.reaches(&["Look inside", "Open the full graph", "Back to the result"]);
        seen.enter("Look inside");
        seen.reaches(&["Application Core", "All parts"]);
    }
}

#[test]
fn the_next_step_is_in_sight_in_a_small_window() {
    for size in SIZES {
        let mut seen = at_found(size);
        seen.in_sight("Start");
        seen.app.choosing = true;
        seen.settle();
        seen.in_sight("Start");
        let mut seen = after_a_run(size, false);
        seen.in_sight("Run the app");
        seen.app.go(Screen::Needs);
        seen.settle();
        seen.in_sight("Read one side by side");
        seen.in_sight("Back to the result");
    }
}

#[test]
fn every_screen_gives_the_numbers_of_the_report_in_the_same_words() {
    let mut seen = after_a_run(SIZES[0], false);
    let counts = conv_core::report::counts(&report(false));
    assert_eq!(
        (counts.converted, counts.needs_review, counts.manual),
        (1, 2, 6)
    );
    seen.says("Your API code");
    for label in ["Converted 1", "Please check 2", "Left for you 6"] {
        seen.says(label);
    }
    seen.app.go(Screen::Needs);
    seen.settle();
    seen.says("Left for you: 6. Please check: 2. In 3 groups.");
    seen.app.go(Screen::Map);
    seen.settle();
    seen.says("1 converted\n2 written, please check\n3 left for you");
    seen.says("Main folder");
    seen.says("Nothing to write here");
}

#[test]
fn a_missing_model_is_said_while_working_and_after() {
    let mut seen = at_found(SIZES[0]);
    seen.app.go(Screen::Working);
    seen.app.no_model = true;
    seen.settle();
    seen.says(logic::NO_MODEL);
    seen.says("Splash or Ollama");
    let seen = after_a_run(SIZES[0], true);
    seen.says(logic::NO_MODEL);
    seen.says("AI wrote nothing");
    let seen = after_a_run(SIZES[0], false);
    seen.says("No AI wrote code in this run.");
}

#[test]
fn progress_dialogs_and_steps_have_names() {
    let mut seen = at_found(SIZES[0]);
    seen.app.go(Screen::Working);
    seen.app.working.done = Some((1, 4));
    seen.settle();
    seen.says("Progress of this step");
    seen.says("Convert, current step");
    seen.app.sheet = Some(Sheet::Help);
    seen.settle();
    let named = seen
        .nodes
        .values()
        .any(|n| n.role() == Role::Dialog && Seen::name(n) == "Help");
    let dialogs: Vec<_> = seen
        .nodes
        .values()
        .filter(|n| n.role() == Role::Dialog)
        .map(Seen::name)
        .collect();
    assert!(named, "{dialogs:?}");
}

#[test]
fn a_path_can_be_typed_and_a_folder_that_is_not_there_is_said() {
    let mut seen = Seen::new(SIZES[0]);
    let mut reached = false;
    for _ in 0..20 {
        seen.press(Key::Tab, Modifiers::NONE);
        reached = seen
            .nodes
            .get(&seen.focus)
            .is_some_and(|n| n.role() == Role::TextInput);
        if reached {
            break;
        }
    }
    assert!(reached, "the path field: {}", seen.text());
    seen.frame(vec![Event::Paste("\"/no/such/shop\"".into())]);
    seen.press(Key::Enter, Modifiers::NONE);
    assert_eq!(seen.app.screen, Screen::Wrong);
    seen.says("I could not open that folder");
    seen.says("There is no folder at /no/such/shop.");

    let file = tempfile::NamedTempFile::new().unwrap();
    seen.app.typed = file.path().display().to_string();
    seen.enter("Look");
    seen.says("That is a file.");
}

#[test]
fn a_folder_given_during_work_is_answered() {
    let mut seen = at_found(SIZES[0]);
    seen.app.go(Screen::Working);
    seen.app.look(Path::new("/tmp"), &seen.context);
    seen.settle();
    assert_eq!(seen.app.screen, Screen::Working);
    seen.says("I did not take that folder");
}

fn listens(_: &Path) -> Result<Command, String> {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        "echo 'Listening on http://127.0.0.1:5999. 127.0.0.1 is this computer only'; sleep 60",
    ]);
    Ok(command)
}

fn fails(_: &Path) -> Result<Command, String> {
    let mut command = Command::new("sh");
    command.args(["-c", "echo 'Error: the setting DB is missing' >&2; exit 1"]);
    Ok(command)
}

fn wait(seen: &mut Seen, until: impl Fn(&App) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    while !until(&seen.app) {
        assert!(Instant::now() < limit, "{}", seen.text());
        std::thread::sleep(Duration::from_millis(20));
        seen.frame(Vec::new());
    }
    seen.settle();
}

#[cfg(unix)]
#[test]
fn a_started_app_is_shown_running_with_its_address_and_stop_on_every_screen() {
    let mut seen = after_a_run(SIZES[0], false);
    seen.app.runner = listens;
    seen.enter("Run the app");
    wait(&mut seen, |app| app.address().is_some());
    seen.says("Running at http://127.0.0.1:5999");
    seen.says("Working address: GET /api/Products/ping");
    seen.says("1 web address has no login check");
    seen.enter("Open it in the browser");
    assert!(
        OPENED
            .lock()
            .unwrap()
            .contains(&"http://127.0.0.1:5999/api/Products/ping".to_owned())
    );
    for screen in [Screen::Start, Screen::Found, Screen::Needs, Screen::Map] {
        seen.app.go(screen);
        seen.settle();
        seen.in_sight("Stop the app");
    }
    seen.enter("Stop the app");
    assert!(seen.app.running.is_none());

    seen.app.runner = fails;
    seen.app.run_app(&seen.context);
    wait(&mut seen, |app| app.run_failed.is_some());
    seen.says("Your new app is not running: it failed.");
    seen.says("It started and then stopped with an error.");
}

#[test]
fn a_name_in_another_script_is_drawn_with_a_font_of_this_computer() {
    if !Path::new("/System/Library/Fonts/Supplemental/Arial Unicode.ttf").exists() {
        return;
    }
    let seen = Seen::new(SIZES[0]);
    let font = egui::FontId::proportional(15.0);
    for c in "ショップ店".chars() {
        assert!(
            seen.context.fonts_mut(|f| f.has_glyph(&font, c)),
            "no letter for {c}"
        );
    }
}

/// A made-up app on disk, so that its values can be read and hidden.
fn made_up_app() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().canonicalize().unwrap().join("shop");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("A.cs"),
        "namespace Shop;\nclass Orders\n{\n    int Save0() => Use(\"ZQKPANIC1\");\n    \
         string K = \"blue horse\";\n}\n",
    )
    .unwrap();
    std::fs::write(
        source.join("appsettings.json"),
        "{\"Db\": {\"Word\": \"ZQKSETTING\", \"User\": \"carol\"}}",
    )
    .unwrap();
    (tmp, source)
}

fn fails_with_secrets(_: &Path) -> Result<Command, String> {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        "echo \"Error: password ZQKPANIC1 'ZQKPANIC3' blue horse carol ZQKSETTING refused\" >&2; exit 1",
    ]);
    Ok(command)
}

#[cfg(unix)]
#[test]
fn a_failed_start_shows_our_reason_and_the_apps_words_only_on_request() {
    let (_tmp, source) = made_up_app();
    let mut seen = after_a_run(SIZES[0], false);
    seen.app.found.as_mut().unwrap().source = source;
    seen.app.runner = fails_with_secrets;
    seen.app.run_app(&seen.context);
    wait(&mut seen, |app| app.run_failed.is_some());
    seen.says("It started and then stopped with an error.");
    assert!(!seen.text().contains("refused"), "{}", seen.text());

    seen.enter("Show details");
    seen.says("may hold private data");
    seen.says("refused");
    for planted in ["ZQK", "blue", "horse", "carol"] {
        assert!(
            !seen.text().contains(planted),
            "{planted}:\n{}",
            seen.text()
        );
    }
}

#[test]
fn looking_can_be_cancelled_and_a_clearly_wrong_folder_is_asked_about() {
    let mut seen = Seen::new(SIZES[1]);
    seen.app.go(Screen::Looking);
    seen.settle();
    seen.in_sight("Cancel");
    seen.press(Key::Escape, Modifiers::NONE);
    assert_eq!(seen.app.screen, Screen::Start);
    seen.app.go(Screen::Looking);
    seen.settle();
    seen.enter("Cancel");
    assert_eq!(seen.app.screen, Screen::Start);

    let (_tmp, home) = made_up_app();
    seen.app.home = Some(home.clone());
    for folder in [Path::new("/"), &home, home.parent().unwrap()] {
        seen.app.look(folder, &seen.context);
        seen.settle();
        assert_eq!(seen.app.screen, Screen::Ask, "{folder:?}");
        seen.in_sight("Choose another folder");
        seen.reaches(&["Choose another folder", "Look anyway"]);
    }
    seen.app.look(&home, &seen.context);
    seen.settle();
    seen.enter("Look anyway");
    wait(&mut seen, |app| app.screen != Screen::Looking);
    assert_ne!(seen.app.screen, Screen::Ask);
}

fn shared_report() -> Report {
    let mut report = report(false);
    report.sharing = serde_json::from_value(json!({
        "secrets": [{"file": "src/a.rs", "line": 7, "name": "AdminPassword"}],
        "access": [{"symbol": "A.cs::Shop.Orders.Sign0", "file": "A.cs", "line": 3,
                    "why": "answers 401 or 403"}],
        "unread": []
    }))
    .unwrap();
    report
}

#[test]
fn the_window_warns_before_sharing_with_names_and_places() {
    for size in SIZES {
        let mut seen = after_a_run(size, false);
        seen.app.show_report(shared_report());
        seen.settle();
        seen.says("1 secret is written in the new code");
        seen.says("1 function decides who gets in");
        seen.says("1 web address has no login check");
        seen.enter("See where");
        for place in [
            "src/a.rs line 7: AdminPassword",
            "Orders.Sign0, A.cs line 3: answers 401 or 403",
            "GET /api/Products/ping",
        ] {
            seen.says(place);
        }
    }
}

/// A result with every group, both warnings and three steps.
fn full_report() -> Report {
    let mut report = shared_report();
    report.check = serde_json::from_value(json!("failed")).unwrap();
    report.apart = serde_json::from_value(json!([
        {"symbol": "A.cs::Shop.Orders.Save0", "group": "not_api", "why": "made up"},
        {"symbol": "A.cs::Shop.Orders.Save1", "group": "taken_over", "why": "made up"}
    ]))
    .unwrap();
    // Many addresses take two rows of dots, as a real app has.
    // None answers: the longest headline.
    report.routes[0].open = false;
    let one = report.routes[1].clone();
    report.routes.extend(std::iter::repeat_n(one, 40));
    report.sharing.as_mut().unwrap().handled = serde_json::from_value(json!([
        {"file": "src/a.rs", "line": 9, "name": "CreateToken"}
    ]))
    .unwrap();
    report
}

#[test]
fn the_result_needs_no_scrolling_at_1000_by_700() {
    let mut seen = after_a_run(SIZES[0], false);
    seen.app.show_report(full_report());
    seen.settle();
    let steps = conv_core::shares::plain(seen.app.report.as_ref().unwrap()).next;
    assert_eq!(steps.len(), 3, "{steps:?}");
    for (at, step) in steps.iter().enumerate() {
        seen.in_view(&format!("{}. {step}", at + 1));
    }
    for label in ["Converted 1", "Please check 2", "Left for you 4"] {
        seen.in_view(label);
    }
    for control in ["See the details", "See where", "Convert again"] {
        seen.in_view(control);
    }
}

#[test]
fn the_other_groups_and_the_places_that_handle_secrets_are_behind_the_details() {
    for size in SIZES {
        let mut seen = after_a_run(size, false);
        seen.app.show_report(full_report());
        seen.settle();
        let text = seen.text();
        assert!(!text.contains("Not part of an API"), "{text}");
        assert!(!text.contains("CreateToken"), "{text}");
        seen.enter("See the details");
        seen.says("Not part of an API: 1.");
        seen.says("Taken over by the new app: 1.");
        seen.press(Key::Escape, Modifiers::NONE);
        seen.enter("See where");
        seen.says("Places that handle secrets");
        seen.says("src/a.rs line 9: CreateToken");
    }
}

#[test]
fn larger_text_keeps_every_control_inside_the_width() {
    // Text set one and a half times as large: the same window holds less.
    for scale in [1.25, 1.5] {
        let mut seen = after_a_run([1000.0 / scale, 700.0 / scale], false);
        seen.app.show_report(full_report());
        seen.settle();
        seen.reaches(&["Map of your app", "See the details", "Convert again"]);
        let width = seen.size[0];
        for node in seen.nodes.values() {
            if let Some(bounds) = node.bounds() {
                let name = Seen::name(node);
                assert!(
                    name.is_empty() || bounds.x1 as f32 <= width + 1.0,
                    "{name:?} is cut off at {scale}"
                );
            }
        }
    }
}

static SAVE_TO: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

#[test]
fn the_list_of_what_is_left_can_be_copied_and_saved() {
    let (tmp, source) = made_up_app();
    let mut seen = after_a_run(SIZES[0], false);
    seen.app.found.as_mut().unwrap().source.clone_from(&source);
    // The id the tool itself gives the function of the made-up file.
    let text = std::fs::read_to_string(source.join("A.cs")).unwrap();
    let index = CSharp.index(&SourceFile::new("A.cs", text));
    let mut ids = index.value.symbols.iter().map(|s| &s.id.0);
    let id = ids.find(|id| id.contains("Save0")).unwrap().clone();
    let left = seen.app.causes.iter_mut().flat_map(|c| &mut c.functions);
    for left in left.filter(|l| l.name == "Orders.Save0") {
        left.symbol.clone_from(&id);
    }
    seen.app.go(Screen::Needs);
    seen.settle();
    seen.reaches(&["Copy the list", "Save the list"]);

    let list = crate::list::csv(&seen.app.causes, &seen.app.found.as_ref().unwrap().source);
    let lines: Vec<&str> = list.lines().collect();
    assert_eq!(lines[0], "group,name,file,line,reason");
    assert_eq!(lines.len(), 1 + 8);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Database code,Orders.Save0,A.cs,4,")),
        "{list}"
    );
    let groups: Vec<&str> = lines[1..]
        .iter()
        .filter_map(|l| l.split(',').next())
        .collect();
    let mut together = groups.clone();
    together.dedup();
    assert_eq!(together.len(), 3, "{groups:?}");
    assert!(!list.contains("ZQK"));

    *SAVE_TO.lock().unwrap() = Some(tmp.path().to_owned());
    seen.app.pick = |_| SAVE_TO.lock().unwrap().clone();
    seen.enter("Save the list");
    let saved = tmp.path().join("left-for-you.csv");
    assert_eq!(std::fs::read_to_string(saved).unwrap(), list);
    seen.enter("Save the list");
    assert!(tmp.path().join("left-for-you-2.csv").exists());

    seen.enter("Copy the list");
    seen.says("Copied");
}

#[cfg(unix)]
#[test]
fn the_bar_of_the_started_app_leaves_the_buttons_of_the_result_in_sight() {
    for runner in [listens as fn(&Path) -> Result<Command, String>, fails] {
        let mut seen = after_a_run(SIZES[0], false);
        seen.app.show_report(shared_report());
        seen.app.runner = runner;
        seen.app.run_app(&seen.context);
        wait(&mut seen, |app| {
            app.address().is_some() || app.run_failed.is_some()
        });
        // The bottom bar starts with the line about the next step.
        let top_of_bar = seen
            .nodes
            .values()
            .filter(|n| Seen::name(n).starts_with("Next: "))
            .filter_map(|n| n.bounds())
            .map(|b| b.y0)
            .fold(f64::MAX, f64::min);
        for wanted in ["Open the folder", "Convert again", "See where"] {
            let end = seen
                .nodes
                .values()
                .filter(|n| Seen::name(n) == wanted)
                .filter_map(|n| n.bounds())
                .map(|b| b.y1)
                .fold(0.0, f64::max);
            assert!(
                end > 0.0 && end < top_of_bar - 8.0,
                "{wanted:?} ends at {end}, the bar starts at {top_of_bar}"
            );
        }
        seen.app.stop_running();
    }
}

#[test]
fn a_part_opens_at_its_title() {
    let mut seen = after_a_run(SIZES[1], false);
    let part = seen.app.parts[0].clone();
    seen.app.parts = std::iter::repeat_n(part, 30).collect();
    seen.app.go(Screen::Map);
    seen.settle();
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -600.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    };
    seen.frame(vec![Event::PointerMoved(egui::pos2(300.0, 200.0)), wheel]);
    seen.settle();
    seen.app.part = Some(3);
    seen.settle();
    let top = seen
        .nodes
        .values()
        .filter(|n| Seen::name(n) == "Web")
        .filter_map(|n| n.bounds())
        .map(|b| b.y0)
        .fold(f64::MAX, f64::min);
    assert!(
        top > 40.0 && top < 250.0,
        "title at {top}:\n{}",
        seen.text()
    );
}
