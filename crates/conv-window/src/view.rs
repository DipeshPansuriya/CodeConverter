//! Drawing look A. It reads the state and calls its actions; it decides no
//! wording about a result (that is in `logic`).

use conv_core::model::Report;
use conv_core::shares;
use egui::{Align, Layout, Response, RichText, ScrollArea, Stroke, Ui, vec2};

use crate::app::{App, Screen, Sheet};
use crate::logic::{self, addresses, short_path, wrappable};
use crate::side::Side;
use crate::theme::{self, Icon, bold, card, focusable, muted, palette, primary, secondary, tile};
use crate::work;

pub fn show(app: &mut App, ui: &mut Ui) {
    keys(app, ui.ctx());
    header(app, ui);
    running(app, ui);
    footer(app, ui);
    let p = palette(ui);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg))
        .show(ui, |ui| {
            // A new screen fades in, and starts at its top.
            let id = egui::Id::unique(("screen", app.screen as u8, app.part));
            let entered = ui.ctx().cumulative_pass_nr_for_screen(id);
            let new = entered == ui.ctx().cumulative_pass_nr();
            let shown = ui.ctx().animate_bool_with_time_and_easing(
                id.with(entered),
                true,
                0.25,
                egui::emath::easing::cubic_out,
            );
            ui.set_opacity(shown);
            let mut area = ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink([false, false]);
            if new {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show(ui, |ui| column(app, ui, id));
        });
    sheets(app, ui.ctx());
}

/// Remembers when the current screen was entered.
trait Entered {
    fn cumulative_pass_nr_for_screen(&self, id: egui::Id) -> u64;
}

impl Entered for egui::Context {
    fn cumulative_pass_nr_for_screen(&self, id: egui::Id) -> u64 {
        let pass = self.cumulative_pass_nr();
        self.data_mut(|d| {
            let last = d.get_temp::<(egui::Id, u64)>(egui::Id::unique("entered"));
            match last {
                Some((screen, at)) if screen == id => at,
                _ => {
                    d.insert_temp(egui::Id::unique("entered"), (id, pass));
                    pass
                }
            }
        })
    }
}

/// The content, in one centred column, in the middle of the height if short.
fn column(app: &mut App, ui: &mut Ui, id: egui::Id) {
    let full = ui.available_width();
    let width = (full - 40.0).clamp(280.0, 780.0);
    let height = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let above = ((ui.clip_rect().height() - height) / 2.0).max(8.0);
    ui.add_space(above);
    let used = ui
        .horizontal(|ui| {
            ui.add_space(((full - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                match app.screen {
                    Screen::Start => start(app, ui),
                    Screen::Looking => looking(ui),
                    Screen::Ask => ask(app, ui),
                    Screen::Wrong => wrong(app, ui),
                    Screen::Found => found(app, ui),
                    Screen::Working => working(app, ui),
                    Screen::Result => result(app, ui),
                    Screen::Needs => needs(app, ui),
                    Screen::Map => map(app, ui),
                }
                if let Some(note) = app.note.clone()
                    && app.screen != Screen::Wrong
                {
                    ui.add_space(12.0);
                    notice(ui, &note);
                }
            });
        })
        .response
        .rect
        .height();
    ui.add_space(16.0);
    if (used - height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
}

fn keys(app: &mut App, context: &egui::Context) {
    // Keys typed into the path field are text.
    if app.sheet.is_some() || context.egui_wants_keyboard_input() {
        return;
    }
    let (o, help, back) = context.input(|i| {
        (
            i.key_pressed(egui::Key::O) && !i.modifiers.any(),
            i.key_pressed(egui::Key::Questionmark),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if o && app.screen != Screen::Working {
        app.choose(context);
    }
    if help {
        app.sheet = Some(Sheet::Help);
    }
    if back {
        match app.screen {
            Screen::Looking => app.cancel_look(),
            Screen::Ask => app.go(Screen::Start),
            Screen::Map if app.part.is_some() => app.part = None,
            Screen::Needs | Screen::Map => app.go(Screen::Result),
            Screen::Found | Screen::Wrong | Screen::Result => app.go(Screen::Start),
            _ => {}
        }
    }
}

fn header(app: &mut App, ui: &mut Ui) {
    let p = palette(ui);
    egui::Panel::top("top")
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(egui::Margin::symmetric(22, 12)),
        )
        .show(ui, |ui| {
            let wide = ui.available_width() > 720.0;
            ui.horizontal(|ui| {
                tile(ui, Icon::Arrow, 28.0, p.accent, p.on_accent);
                if app.screen == Screen::Working || app.screen == Screen::Start {
                    ui.label(bold("CodeConverter", 15.0));
                } else {
                    let brand = ui.add(egui::Button::new(bold("CodeConverter", 15.0)).frame(false));
                    if focusable(ui, brand).clicked() {
                        app.go(Screen::Start);
                    }
                }
                ui.add_space(if wide { 70.0 } else { 14.0 });
                steps(app, ui, wide);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let help = ui.button("? Help");
                    if focusable(ui, help).clicked() {
                        app.sheet = Some(Sheet::Help);
                    }
                    let dark = ui.visuals().dark_mode;
                    let other = ui.button(if dark { "Light" } else { "Dark" });
                    if focusable(ui, other).clicked() {
                        ui.ctx().set_theme(if dark {
                            egui::ThemePreference::Light
                        } else {
                            egui::ThemePreference::Dark
                        });
                    }
                });
            });
        });
}

/// The started app, on every screen: its state, its address and Stop.
fn running(app: &mut App, ui: &mut Ui) {
    if app.running.is_none() && app.run_failed.is_none() {
        return;
    }
    let p = palette(ui);
    let address = app.address();
    let found = app.report.as_ref().and_then(logic::working_address);
    let warning = app.report.as_ref().and_then(logic::warning);
    let share = app.report.as_ref().and_then(logic::share_warning);
    egui::Panel::top("running")
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(p.accent_soft)
                .inner_margin(egui::Margin::symmetric(22, 6)),
        )
        .show(ui, |ui| {
            if address.is_none() && app.running.is_some() {
                // Watch the clock of the app that is starting.
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
            }
            let head = match (&app.running, &address) {
                (Some(_), None) => "Starting your new app. It is being built first.".to_owned(),
                (Some(_), Some(at)) => format!("Running at http://{at} (this computer only)"),
                (None, _) => "Your new app is not running: it failed.".to_owned(),
            };
            ui.add(egui::Label::new(bold(head, 15.0)).wrap());
            if let (None, Some(why)) = (&app.running, &app.run_failed) {
                ui.add(egui::Label::new(wrappable(why)).wrap());
            }
            if app.running.is_some()
                && let Some(warning) = &warning
            {
                ui.add(egui::Label::new(RichText::new(warning).color(p.warn).size(13.0)).wrap());
            }
            if app.running.is_some()
                && let Some(share) = &share
            {
                ui.add(egui::Label::new(RichText::new(share).color(p.warn).size(13.0)).wrap());
            }
            if app.running.is_some()
                && address.is_some()
                && let Some((verb, path, _)) = &found
            {
                let name = format!("Working address: {verb} {}", wrappable(path));
                ui.add(egui::Label::new(name).wrap());
            }
            ui.horizontal_wrapped(|ui| {
                if app.running.is_none() {
                    if app.has_details() && secondary(ui, "Show details").clicked() {
                        app.show_details();
                    }
                    if secondary(ui, "Open the report").clicked() {
                        app.open(&app.out.join(conv_core::pipeline::REPORT_MD));
                    }
                    if secondary(ui, "Dismiss").clicked() {
                        app.run_failed = None;
                    }
                    return;
                }
                if secondary(ui, "Stop the app").clicked() {
                    app.stop_running();
                }
                if let (Some(at), Some((_, path, true))) = (&address, &found)
                    && secondary(ui, "Open it in the browser").clicked()
                {
                    app.hand_over(format!("http://{at}{path}").as_ref());
                }
            });
        });
}

/// The next step of each screen, always in sight whatever the window's size.
fn footer(app: &mut App, ui: &mut Ui) {
    if !matches!(
        app.screen,
        Screen::Looking
            | Screen::Ask
            | Screen::Found
            | Screen::Working
            | Screen::Result
            | Screen::Needs
            | Screen::Map
    ) {
        return;
    }
    let p = palette(ui);
    egui::Panel::bottom("next")
        .frame(
            egui::Frame::new()
                .fill(p.card)
                .inner_margin(egui::Margin::symmetric(22, 8)),
        )
        .show(ui, |ui| {
            ui.vertical_centered(|ui| match app.screen {
                Screen::Looking => {
                    if secondary(ui, "Cancel").clicked() {
                        app.cancel_look();
                    }
                }
                Screen::Ask => next_ask(app, ui),
                Screen::Found => next_found(app, ui),
                Screen::Working => next_working(app, ui),
                Screen::Result => next_result(app, ui),
                Screen::Needs => next_needs(app, ui),
                _ => {
                    if secondary(ui, "Back to the result").clicked() {
                        app.go(Screen::Result);
                    }
                }
            });
        });
}

fn next_ask(app: &mut App, ui: &mut Ui) {
    row(ui, "ask", |ui| {
        if primary(ui, "Choose another folder", false).clicked() {
            app.choose(ui.ctx());
        }
        if secondary(ui, "Look anyway").clicked() {
            app.look_anyway(ui.ctx());
        }
    });
}

fn ask(app: &mut App, ui: &mut Ui) {
    let Some((folder, why)) = &app.asked else {
        return;
    };
    title(ui, "Look at this folder?", why);
    let shown = wrappable(&folder.to_string_lossy());
    ui.add(egui::Label::new(muted(ui, shown)).wrap());
    ui.add_space(6.0);
    let text = "Choose the folder of one app: the one with its .sln or .csproj file. Looking \
                only reads, but a folder this large can take very long.";
    ui.add(egui::Label::new(text).wrap());
}

fn next_found(app: &mut App, ui: &mut Ui) {
    if primary(ui, "Start", true).clicked() {
        app.start(ui.ctx());
    }
    row(ui, "found", |ui| {
        let change = if app.choosing { "Done" } else { "Change" };
        if link(ui, change).clicked() {
            app.choosing = !app.choosing;
        }
        if work::last_report(&app.out).is_some() && link(ui, "Show the last result").clicked() {
            app.open_last();
        }
    });
}

fn next_working(app: &mut App, ui: &mut Ui) {
    ui.add_enabled_ui(!app.stopping, |ui| {
        if secondary(ui, "Stop").clicked() {
            app.stop();
        }
    });
}

fn next_result(app: &mut App, ui: &mut Ui) {
    let Some(report) = &app.report else { return };
    let can_run = logic::run_blocked(report).is_none() && app.running.is_none();
    let left: usize = app.causes.iter().map(|c| c.functions.len()).sum();
    let (head, label) = if can_run {
        (
            "Next: try your new app, on this computer only.",
            "Run the app",
        )
    } else if left > 0 {
        ("Next: finish what is left.", "Show me what to do")
    } else {
        (
            "Next: read what was and was not checked.",
            "Open the report",
        )
    };
    ui.add(egui::Label::new(muted(ui, head)).wrap());
    if primary(ui, label, false).clicked() {
        match label {
            "Run the app" => app.run_app(ui.ctx()),
            "Show me what to do" => app.go(Screen::Needs),
            _ => app.open(&app.out.join(conv_core::pipeline::REPORT_MD)),
        }
    }
}

fn next_needs(app: &mut App, ui: &mut Ui) {
    let first = app
        .causes
        .get(app.cause)
        .and_then(|c| c.functions.first())
        .cloned();
    row(ui, "needs", |ui| {
        if let Some(first) = &first
            && primary(ui, "Read one side by side", false).clicked()
        {
            app.read_code(first);
        }
        if secondary(ui, "Back to the result").clicked() {
            app.go(Screen::Result);
        }
    });
}

fn link(ui: &mut Ui, text: &str) -> Response {
    let response = ui.link(text);
    focusable(ui, response)
}

fn steps(app: &App, ui: &mut Ui, wide: bool) {
    let at = match app.screen {
        Screen::Start | Screen::Looking | Screen::Wrong | Screen::Ask | Screen::Found => 0,
        Screen::Working => 1,
        Screen::Result => 2,
        Screen::Needs | Screen::Map => 3,
    };
    for (i, name) in ["Look", "Convert", "Result", "Finish"].iter().enumerate() {
        if !wide && i != at {
            continue;
        }
        theme::step(ui, i + 1, name, i < at, i == at);
    }
}

fn title(ui: &mut Ui, text: &str, under: &str) {
    ui.vertical_centered(|ui| {
        let size = if ui.available_width() > 640.0 {
            if text.len() > 44 { 28.0 } else { 32.0 }
        } else {
            26.0
        };
        ui.label(bold(text, size));
        if !under.is_empty() {
            ui.add_space(2.0);
            ui.label(muted(ui, under).size(17.0));
        }
    });
    ui.add_space(14.0);
}

fn notice(ui: &mut Ui, text: &str) {
    let p = palette(ui);
    theme::card_frame(p).fill(p.warn_soft).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            tile(ui, Icon::Warn, 30.0, p.warn_soft, p.warn);
            ui.add(egui::Label::new(wrappable(text)).wrap());
        });
    });
}

/// Buttons in one centred row that wraps when the window is narrow.
fn row(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(id);
    let width = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let left = ((ui.available_width() - width) / 2.0).max(0.0);
    let used = ui
        .horizontal_wrapped(|ui| {
            ui.add_space(left);
            let from = ui.cursor().left();
            add(ui);
            ui.min_rect().right() - from
        })
        .inner;
    if (used - width).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
}

fn big_icon(ui: &mut Ui, icon: Icon, warn: bool) {
    let p = palette(ui);
    let (back, ink) = if warn {
        (p.warn_soft, p.warn)
    } else {
        (p.accent_soft, p.accent)
    };
    ui.vertical_centered(|ui| tile(ui, icon, 64.0, back, ink));
}

fn start(app: &mut App, ui: &mut Ui) {
    title(
        ui,
        "Let's move your app to Rust",
        "Show me the folder. I look first and change nothing.",
    );
    let p = palette(ui);
    let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
    theme::card_frame(p)
        .fill(if hovering { p.accent_soft } else { p.card })
        .stroke(Stroke::new(1.5, if hovering { p.accent } else { p.line }))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                tile(ui, Icon::Folder, 56.0, p.accent_soft, p.accent);
                ui.label(bold("Drop your app's folder here", 18.0));
                ui.label(muted(
                    ui,
                    "A C# web app. The new code goes to a new folder.",
                ));
                ui.add_space(6.0);
                if primary(ui, "Choose folder", true).clicked() {
                    app.choose(ui.ctx());
                }
                ui.add_space(4.0);
            });
            path_field(app, ui);
        });
    if app.recent.is_empty() {
        return;
    }
    ui.add_space(14.0);
    ui.label(muted(ui, "Recent"));
    let mut chosen = None;
    for recent in &app.recent {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 90.0).max(160.0));
                    let name = recent.source.file_name().unwrap_or_default();
                    ui.label(bold(name.to_string_lossy(), 15.0));
                    let path = wrappable(&short_path(&recent.source, app.home.as_deref()));
                    ui.add(egui::Label::new(muted(ui, path).size(13.0)).wrap());
                    ui.label(muted(ui, &recent.said).size(13.0));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary(ui, "Open").clicked() {
                        chosen = Some(recent.source.clone());
                    }
                });
            });
        });
    }
    if let Some(folder) = chosen {
        app.look(&folder, ui.ctx());
    }
}

/// Where a path is typed or pasted.
fn path_field(app: &mut App, ui: &mut Ui) {
    let name = ui.label(muted(ui, "Or type or paste the folder's path").size(13.0));
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 90.0).max(120.0);
        let field = ui.add(
            egui::TextEdit::singleline(&mut app.typed)
                .desired_width(width)
                .margin(egui::Margin::symmetric(8, 8)),
        );
        let field = focusable(ui, field.labelled_by(name.id));
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if secondary(ui, "Look").clicked() || entered {
            app.look_typed(ui.ctx());
        }
    });
}

fn looking(ui: &mut Ui) {
    title(
        ui,
        "I am looking at your app",
        "Only reading. Nothing is changed.",
    );
    ui.vertical_centered(|ui| {
        let spinner = ui.add(egui::Spinner::new().size(48.0));
        ui.ctx()
            .accesskit_node_builder(spinner.id, |n| n.set_label("Looking at your app"));
    });
}

fn wrong(app: &mut App, ui: &mut Ui) {
    big_icon(ui, Icon::Warn, true);
    if app.cannot_open {
        title(ui, "I could not open that folder", "Nothing was changed.");
    } else {
        title(
            ui,
            "I see no C# app in that folder",
            "Choose the folder with your app's project file (its name ends in .sln or .csproj). \
             Nothing was changed.",
        );
    }
    if let Some(why) = app.note.clone() {
        notice(ui, &why);
        ui.add_space(8.0);
    }
    ui.vertical_centered(|ui| {
        if primary(ui, "Choose another folder", true).clicked() {
            app.choose(ui.ctx());
        }
    });
    ui.add_space(8.0);
    path_field(app, ui);
}

fn fact(ui: &mut Ui, icon: Icon, head: &str, under: &str) {
    let p = palette(ui);
    card(ui, |ui| {
        ui.horizontal(|ui| {
            tile(ui, icon, 42.0, p.accent_soft, p.accent);
            ui.vertical(|ui| {
                ui.add(egui::Label::new(bold(head, 17.0)).wrap());
                ui.add(egui::Label::new(muted(ui, under).size(13.5)).wrap());
            });
        });
    });
}

/// Two places side by side, or one under the other when the window is narrow.
fn pair(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    if ui.available_width() < 600.0 {
        left(ui);
        right(ui);
    } else {
        ui.columns(2, |columns| {
            left(&mut columns[0]);
            right(&mut columns[1]);
        });
    }
}

fn many(n: usize, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

fn found(app: &mut App, ui: &mut Ui) {
    let Some(found) = app.found.clone() else {
        return;
    };
    let name = found
        .source
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let place = wrappable(&short_path(&found.source, app.home.as_deref()));
    title(ui, "I found your app", &format!("{name}, in {place}"));
    // What was asked for stands where it is seen at once.
    if app.choosing {
        choices(app, ui);
    }
    pair(
        ui,
        |ui| fact(ui, Icon::Window, "C# web app", "It keeps working as it is"),
        |ui| {
            let head = many(found.routes, "web address", "web addresses");
            fact(ui, Icon::Globe, &head, "What browsers and programs call");
        },
    );
    pair(
        ui,
        |ui| {
            let head = many(found.tables, "database table", "database tables");
            fact(ui, Icon::Table, &head, "Your database is never changed");
        },
        |ui| {
            let head = many(found.functions, "function", "functions");
            let under = format!(
                "Small pieces of code, in {}",
                many(found.files, "file", "files")
            );
            fact(ui, Icon::Code, &head, &under);
        },
    );
    card(ui, |ui| {
        ui.add(egui::Label::new(bold("I can write part of it in Rust now.", 15.0)).wrap());
        ui.add(
            egui::Label::new(
                "The rest is listed for you, with what to do. Screens are not converted.",
            )
            .wrap(),
        );
    });
    let ai = if app.local_ai {
        "AI on this computer may help."
    } else {
        "No AI: fixed rules only."
    };
    let out = wrappable(&short_path(&app.out, app.home.as_deref()));
    let text = format!("The new code goes to {out}. {ai} Your old app is not run.");
    ui.add(egui::Label::new(muted(ui, text).size(13.5)).wrap());
}

fn choices(app: &mut App, ui: &mut Ui) {
    card(ui, |ui| {
        ui.label(bold("Who may help with the code", 15.0));
        let with = ui.radio_value(&mut app.local_ai, true, "AI on this computer");
        focusable(ui, with);
        let hint = "Your code stays here. It needs Splash or Ollama (AI programs that run on \
                    this computer) to be running; without one, AI writes nothing.";
        ui.add(egui::Label::new(muted(ui, hint).size(13.0)).wrap());
        let without = ui.radio_value(&mut app.local_ai, false, "No AI, fixed rules only");
        focusable(ui, without);
        ui.add_space(8.0);
        ui.label(bold("Where the new code goes", 15.0));
        let out = wrappable(&short_path(&app.out, app.home.as_deref()));
        ui.add(egui::Label::new(out).wrap());
        if secondary(ui, "Choose another place").clicked()
            && let Some(folder) = (app.pick)("Put the new code inside this folder")
        {
            app.set_out(&folder);
        }
    });
}

fn count(ui: &mut Ui, number: Option<u64>, what: &str) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            let number = number.map_or_else(|| "...".into(), |n| n.to_string());
            ui.label(bold(number, 28.0));
            ui.add(egui::Label::new(muted(ui, what)).wrap());
        });
    });
}

fn working(app: &mut App, ui: &mut Ui) {
    // The clock and the pulse move.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(50));
    let under = if app.stopping {
        "Stopping. I finish the step in hand so that nothing is left half done."
    } else {
        "You can leave this running. I will not ask anything else."
    };
    title(ui, app.working.sentence(), under);
    theme::journey(
        ui,
        &["Read", "Map", "Write Rust", "Check it builds"],
        app.working.step,
    );
    ui.add_space(14.0);
    card(ui, |ui| {
        ui.label(muted(ui, "Now"));
        let item = if app.working.item.is_empty() {
            "Getting ready".to_owned()
        } else {
            wrappable(&app.working.item)
        };
        ui.add(egui::Label::new(RichText::new(item).monospace().size(14.0)).wrap());
        if let Some((done, total)) = app.working.done {
            let bar = ui.add(
                egui::ProgressBar::new(done as f32 / total as f32)
                    .desired_height(10.0)
                    .fill(palette(ui).accent),
            );
            ui.ctx()
                .accesskit_node_builder(bar.id, |n| n.set_label("Progress of this step"));
            ui.label(muted(ui, format!("{done} of {total} in this step")).size(13.0));
        } else if app.working.step == 3 {
            let text = "The first build downloads the parts it needs from the internet. It can \
                        take a few minutes.";
            ui.add(egui::Label::new(muted(ui, text).size(13.0)).wrap());
        }
    });
    pair(
        ui,
        |ui| count(ui, app.working.written, "functions with Rust code so far"),
        |ui| count(ui, app.working.functions, "functions to go through"),
    );
    if app.no_model {
        let text = format!(
            "{} AI writes nothing in this run; fixed rules still work. {}",
            logic::NO_MODEL,
            logic::START_MODEL
        );
        notice(ui, &text);
    }
    ui.add_space(10.0);
    ui.vertical_centered(|ui| {
        let seconds = app.started.elapsed().as_secs();
        ui.label(muted(
            ui,
            format!("{}:{:02} so far", seconds / 60, seconds % 60),
        ));
    });
}

/// One line and the dots: the height is needed for what is to be read.
fn side(ui: &mut Ui, new: bool, head: &str, total: usize, filled: usize, said: &str) {
    let p = palette(ui);
    theme::card_frame(p)
        .fill(if new { p.bg } else { p.card })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(bold(format!("{head}: {said}"), 15.0));
                let color = if new { p.accent } else { p.line_strong };
                theme::dots(ui, total, filled, color, said);
            });
        });
}

/// The height the result needs to show its pictures and still end in sight.
const ROOM_FOR_PICTURES: f32 = 520.0;
/// Below this height (the bar of a started app, say) only what is to be read
/// and pressed stays.
const SHORT: f32 = 470.0;

fn result(app: &mut App, ui: &mut Ui) {
    let Some(report) = &app.report else { return };
    let at = addresses(report);
    let (top, under) = logic::headline(report);
    let blocked = logic::run_blocked(report);
    let short = ui.clip_rect().height() < SHORT;
    // Two lines of headline would push the last links out of a small window.
    let top = if ui.available_width() > 700.0 {
        top.replace('\n', " ")
    } else {
        top
    };
    title(ui, &top, if short { "" } else { &under });
    // With the bar of a started app there is no room for the two pictures.
    let tall = ui.clip_rect().height() >= ROOM_FOR_PICTURES;
    if at.found > 0 && !tall && !short {
        let new = many(at.working, "address answers", "addresses answer");
        let old = many(at.found, "address", "addresses");
        ui.add(egui::Label::new(format!("Your old app: {old}. Your new app: {new}.")).wrap());
    }
    if at.found > 0 && tall {
        let old = many(at.found, "address", "addresses");
        let new = many(at.working, "address answers", "addresses answer");
        if ui.available_width() < 600.0 {
            side(ui, false, "Your old app", at.found, at.found, &old);
            side(ui, true, "Your new app", at.found, at.working, &new);
        } else {
            let each = (ui.available_width() - 60.0) / 2.0;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(each);
                    side(ui, false, "Your old app", at.found, at.found, &old);
                });
                let p = palette(ui);
                ui.vertical(|ui| {
                    ui.add_space(14.0);
                    tile(ui, Icon::Arrow, 40.0, p.bg, p.accent);
                });
                ui.vertical(|ui| {
                    ui.set_width(each);
                    side(ui, true, "Your new app", at.found, at.working, &new);
                });
            });
        }
    }
    api_code(ui, report, short);
    let share = [logic::share_warning(report), logic::warning(report)];
    let share: Vec<String> = share.into_iter().flatten().collect();
    if !share.is_empty() {
        notice(ui, &share.join(" "));
    }
    let handled = report
        .sharing
        .as_ref()
        .is_some_and(|s| !s.handled.is_empty());
    let places = !share.is_empty() || handled;
    let said = logic::plain(report);
    let apart = !said.apart.is_empty();
    if let Some(why) = blocked.filter(|_| at.working > 0) {
        ui.add(egui::Label::new(muted(ui, why).size(13.0)).wrap());
    }
    ui.label(bold(shares::NEXT, 15.0));
    for (at, step) in said.next.iter().enumerate() {
        ui.add(egui::Label::new(format!("{}. {step}", at + 1)).wrap());
    }
    let left: usize = app.causes.iter().map(|c| c.functions.len()).sum();
    let can_run = blocked.is_none() && app.running.is_none();
    ui.add_space(4.0);
    row(ui, "result", |ui| {
        if can_run && left > 0 && secondary(ui, "See what needs you").clicked() {
            app.go(Screen::Needs);
        }
        if !app.parts.is_empty() && secondary(ui, "Map of your app").clicked() {
            app.part = None;
            app.go(Screen::Map);
        }
        if (can_run || left > 0) && secondary(ui, "Open the report").clicked() {
            app.open(&app.out.join(conv_core::pipeline::REPORT_MD));
        }
    });
    row(ui, "files", |ui| {
        if apart && link(ui, "See the details").clicked() {
            app.sheet = Some(Sheet::Parts);
        }
        if places && link(ui, "See where").clicked() {
            app.sheet = Some(Sheet::Share);
        }
        if link(ui, "Open the folder").clicked() {
            app.open(&app.out.clone());
        }
        if link(ui, "Convert again").clicked() {
            app.go(Screen::Found);
        }
    });
}

fn api_code(ui: &mut Ui, report: &Report, short: bool) {
    let p = palette(ui);
    let api = shares::shares(report).api;
    let parts = [api.converted, api.needs_review, api.manual];
    let colors = [p.accent, p.warn, p.line_strong];
    let labels = ["Converted", "Please check", "Left for you"];
    theme::card_frame(p)
        .inner_margin(egui::Margin::symmetric(18, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !short {
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold("Your API code", 15.0));
                    ui.add(egui::Label::new(muted(ui, logic::ai_said(report)).size(13.0)).wrap());
                });
                theme::three(ui, parts, colors);
            }
            ui.horizontal_wrapped(|ui| {
                if short {
                    ui.label(bold("Your API code", 15.0));
                }
                for ((label, count), color) in labels.into_iter().zip(parts).zip(colors) {
                    theme::key(ui, color);
                    ui.label(format!("{label} {count}"));
                    ui.add_space(14.0);
                }
            });
        });
}

fn needs(app: &mut App, ui: &mut Ui) {
    let count = |written: bool| -> usize {
        let of = app.causes.iter().filter(|c| c.written == written);
        of.map(|c| c.functions.len()).sum()
    };
    let under = format!(
        "Left for you: {}. Please check: {}. In {}.",
        count(false),
        count(true),
        many(app.causes.len(), "group", "groups")
    );
    title(ui, "Let's do the biggest one first", &under);
    let p = palette(ui);
    if let Some(cause) = app.causes.get(app.cause) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(bold(cause.functions.len().to_string(), 44.0).color(p.warn));
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(bold(cause.title, 19.0)).wrap());
                    ui.add(egui::Label::new(muted(ui, cause.what)).wrap());
                });
            });
            ui.add(egui::Label::new(format!("Next: {}", cause.next)).wrap());
            if let Some(first) = cause.functions.first() {
                let text = format!("For example {}", wrappable(&first.name));
                ui.add(egui::Label::new(muted(ui, text).size(13.0)).wrap());
            }
            if secondary(ui, "Show all names").clicked() {
                app.sheet = Some(Sheet::Names(app.cause));
            }
        });
    } else {
        card(ui, |ui| ui.label("Nothing is waiting for you."));
    }
    let waiting = app.report.as_ref().map(logic::addresses_wait);
    if let Some(waiting) = waiting.filter(|w| !w.is_empty()) {
        card(ui, |ui| {
            ui.add(egui::Label::new(bold("What your web addresses wait for", 15.0)).wrap());
            for line in &waiting {
                ui.add(egui::Label::new(line).wrap());
            }
        });
    }
    if !app.local_ai && !app.causes.is_empty() {
        card(ui, |ui| {
            ui.add(
                egui::Label::new("This run used no AI. AI on this computer may write some more.")
                    .wrap(),
            );
            if secondary(ui, "Run again with AI on this computer").clicked() {
                app.local_ai = true;
                app.start(ui.ctx());
            }
        });
    }
    if app.causes.len() > 1 {
        ui.add_space(6.0);
        ui.label(muted(ui, "All groups"));
        for (i, cause) in app.causes.iter().enumerate() {
            let text = format!("{}    {}", cause.functions.len(), cause.title);
            let button = egui::Button::selectable(i == app.cause, text)
                .wrap()
                .min_size(vec2(ui.available_width(), 38.0));
            let button = ui.add(button);
            if focusable(ui, button).clicked() {
                app.cause = i;
            }
        }
    }
    row(ui, "keep", |ui| {
        if !app.causes.is_empty() {
            if secondary(ui, "Copy the list").clicked() {
                app.copy_list(ui.ctx());
            }
            if secondary(ui, "Save the list").clicked() {
                app.save_list();
            }
        }
        if secondary(ui, "Open the report").clicked() {
            app.open(&app.out.join(conv_core::pipeline::REPORT_MD));
        }
    });
}

/// `src/ApplicationCore` as `Application Core`.
pub fn plain_name(folder: &str) -> String {
    if folder == "(top folder)" {
        return "Main folder".into();
    }
    if folder == "(other folders)" {
        return "Other folders".into();
    }
    let last = folder.rsplit('/').next().unwrap_or(folder);
    let mut out = String::new();
    let mut lower = false;
    for c in last.chars() {
        if matches!(c, '.' | '_' | '-') {
            out.push(' ');
            lower = false;
            continue;
        }
        if lower && c.is_uppercase() {
            out.push(' ');
        }
        lower = c.is_lowercase() || c.is_ascii_digit();
        out.push(c);
    }
    out
}

/// The plain name of a part, with its parent folder if two have the same.
fn part_name(parts: &[conv_core::graph_view::Part], at: usize) -> String {
    let folder = &parts[at].name;
    let name = plain_name(folder);
    let twice = parts.iter().filter(|p| plain_name(&p.name) == name).count() > 1;
    match folder.rsplit_once('/') {
        Some((parent, _)) if twice => format!("{name} in {}", plain_name(parent)),
        _ => name,
    }
}

/// The three words every place uses, and nothing where there is nothing.
pub fn states(part: &conv_core::graph_view::Part) -> String {
    if part.functions == 0 {
        return "Nothing to write here".into();
    }
    format!(
        "{} converted\n{} written, please check\n{} left for you",
        part.converted, part.review, part.manual
    )
}

fn part_tile(ui: &mut Ui, app: &App, at: usize) -> bool {
    let part = &app.parts[at];
    card(ui, |ui| {
        ui.add(egui::Label::new(bold(plain_name(&part.name), 15.0)).wrap());
        ui.add(egui::Label::new(muted(ui, wrappable(&part.name)).size(12.5)).wrap());
        let share = (part.converted + part.review) as f32 / part.functions.max(1) as f32;
        theme::bar(ui, share);
        ui.add(egui::Label::new(muted(ui, states(part)).size(13.0)).wrap());
        secondary(ui, "Look inside").clicked()
    })
}

fn names(ui: &mut Ui, app: &App, head: &str, list: &[usize], go: &mut Option<usize>) {
    card(ui, |ui| {
        ui.label(bold(head, 15.0));
        if list.is_empty() {
            ui.label(muted(ui, "No other part"));
        }
        for &at in list {
            if link(ui, &part_name(&app.parts, at)).clicked() {
                *go = Some(at);
            }
        }
    });
}

fn map(app: &mut App, ui: &mut Ui) {
    let mut go = None;
    let mut back = false;
    if let Some(at) = app.part.filter(|&at| at < app.parts.len()) {
        let part = &app.parts[at];
        title(ui, &plain_name(&part.name), &wrappable(&part.name));
        let used_by: Vec<usize> = (0..app.parts.len())
            .filter(|&i| app.parts[i].uses.contains(&at))
            .collect();
        let this = |ui: &mut Ui| {
            card(ui, |ui| {
                ui.label(bold("This part", 15.0));
                ui.add(egui::Label::new(plain_name(&part.name)).wrap());
                ui.add(egui::Label::new(muted(ui, states(part))).wrap());
            });
        };
        // Narrow columns would spread the letters apart.
        if ui.available_width() < 640.0 {
            this(ui);
            names(ui, app, "Used by", &used_by, &mut go);
            names(ui, app, "Uses", &part.uses, &mut go);
        } else {
            ui.columns(3, |c| {
                names(&mut c[0], app, "Used by", &used_by, &mut go);
                this(&mut c[1]);
                names(&mut c[2], app, "Uses", &part.uses, &mut go);
            });
        }
        ui.add_space(8.0);
        ui.vertical_centered(|ui| back = secondary(ui, "All parts").clicked());
    } else {
        title(
            ui,
            "The parts of your app",
            "Choose one to see who uses it.",
        );
        let mut order: Vec<usize> = (0..app.parts.len()).collect();
        order.sort_by_key(|&i| usize::MAX - app.parts[i].functions);
        let per_row = if ui.available_width() < 600.0 { 2 } else { 3 };
        for some in order.chunks(per_row) {
            ui.columns(per_row, |columns| {
                for (column, &at) in columns.iter_mut().zip(some) {
                    if part_tile(column, app, at) {
                        go = Some(at);
                    }
                }
            });
        }
        ui.add_space(8.0);
        row(ui, "map", |ui| {
            if secondary(ui, "Open the full graph").clicked() {
                app.open(&app.out.join(conv_core::graph_view::HTML));
            }
        });
    }
    if go.is_some() {
        app.part = go;
    }
    if back {
        app.part = None;
    }
}

fn code(ui: &mut Ui, head: &str, side: &Side, height: f32) {
    let p = palette(ui);
    egui::Frame::new()
        .fill(p.code)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(12)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(bold(head, 13.0));
                if let Some(note) = &side.note {
                    ui.add(egui::Label::new(wrappable(note)).wrap());
                }
                if side.lines.is_empty() {
                    return;
                }
                ScrollArea::vertical()
                    .id_salt(head)
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (at, line) in side.lines.iter().enumerate() {
                            let marked = side.mark.contains(&at);
                            let back = if marked { p.accent_soft } else { p.code };
                            let edge = if marked { ">" } else { " " };
                            let text = match side.first {
                                Some(first) => format!("{edge}{:>4}  {line}", first + at),
                                None => format!("{edge} {line}"),
                            };
                            let text = RichText::new(text).monospace().color(p.fg);
                            egui::Frame::new().fill(back).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(egui::Label::new(text).wrap());
                            });
                        }
                    });
            });
        });
}

const PARTS: &str = "The parts that are not your API";

fn sheets(app: &mut App, context: &egui::Context) {
    let Some(sheet) = &app.sheet else { return };
    let screen = context.content_rect().size();
    let mut close = false;
    let mut open = None;
    let modal = egui::Modal::new(egui::Id::unique("sheet")).show(context, |ui| {
        let name = match sheet {
            Sheet::Help => "Help".to_owned(),
            Sheet::Names(i) => app.causes.get(*i).map_or("", |c| c.title).to_owned(),
            Sheet::Code { title, .. } => format!("{title}, side by side"),
            Sheet::Details(_) => "What your new app said".to_owned(),
            Sheet::Share => "Before you share this app".to_owned(),
            Sheet::Parts => PARTS.to_owned(),
        };
        let dialog = ui
            .stack()
            .iter()
            .find(|s| s.kind() == Some(egui::UiKind::Modal))
            .map_or_else(|| ui.unique_id(), |s| s.unique_id);
        ui.ctx()
            .accesskit_node_builder(dialog, |n| n.set_label(name));
        let width = match sheet {
            Sheet::Code { .. } => (screen.x - 60.0).min(940.0),
            _ => (screen.x - 60.0).min(520.0),
        };
        ui.set_width(width);
        let head = match sheet {
            Sheet::Help => "Help",
            Sheet::Names(i) => app.causes.get(*i).map_or("", |c| c.title),
            Sheet::Code { title, .. } => title,
            Sheet::Details(_) => "What your new app said",
            Sheet::Share => "Before you share this app",
            Sheet::Parts => PARTS,
        };
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(bold(wrappable(head), 19.0)).wrap());
        });
        ui.add_space(6.0);
        match sheet {
            Sheet::Help => {
                for line in [
                    "O: choose a folder",
                    "Tab and Enter: move and press",
                    "Esc: close or go back",
                    "?: this help",
                ] {
                    ui.label(line);
                }
                ui.add_space(6.0);
                let text = "The tool reads your app and writes a new Rust project in another \
                            folder. Your app is not changed and not run.";
                ui.add(egui::Label::new(muted(ui, text)).wrap());
            }
            Sheet::Names(i) => {
                if let Some(cause) = app.causes.get(*i) {
                    ScrollArea::vertical()
                        .max_height(screen.y - 220.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            // All rows, so that Tab reaches every one.
                            for left in &cause.functions {
                                if link(ui, &left.name).clicked() {
                                    open = Some(left.clone());
                                }
                            }
                        });
                }
            }
            Sheet::Details(lines) => {
                let note = "These are your new app's own words. Values from your code and \
                            settings are hidden, but they may hold private data. Read them \
                            before you send them to anyone.";
                ui.add(egui::Label::new(muted(ui, note).size(13.0)).wrap());
                ScrollArea::vertical()
                    .max_height((screen.y - 260.0).max(100.0))
                    .show(ui, |ui| {
                        for line in lines {
                            ui.add(egui::Label::new(wrappable(line)).wrap());
                        }
                    });
            }
            Sheet::Parts => {
                let said = app.report.as_ref().map(logic::plain);
                for line in said.iter().flat_map(|s| &s.apart) {
                    ui.add(egui::Label::new(line).wrap());
                    ui.add_space(6.0);
                }
            }
            Sheet::Share => {
                let groups = app.report.as_ref().map(logic::share_places);
                ScrollArea::vertical()
                    .max_height((screen.y - 220.0).max(100.0))
                    .show(ui, |ui| {
                        let groups = groups.unwrap_or_default().into_iter();
                        for (head, places) in groups.filter(|g| !g.1.is_empty()) {
                            ui.add(egui::Label::new(bold(head, 15.0)).wrap());
                            for place in places {
                                ui.add(egui::Label::new(wrappable(&place)).wrap());
                            }
                            ui.add_space(6.0);
                        }
                    });
            }
            Sheet::Code { old, new, .. } => {
                let note = "Text in quotes and comments is hidden here.";
                ui.label(muted(ui, note).size(13.0));
                let height = (screen.y - 300.0).max(110.0);
                ui.columns(2, |c| {
                    code(&mut c[0], "Your C#", old, height);
                    code(&mut c[1], "New Rust", new, height);
                });
            }
        }
        ui.add_space(8.0);
        close = secondary(ui, "Close").clicked();
    });
    if let Some(left) = open {
        app.read_code(&left);
    } else if close || modal.should_close() {
        app.sheet = None;
    }
}

#[cfg(test)]
mod tests {
    use conv_core::graph_view::Part;

    use super::*;

    #[test]
    fn folders_read_as_names_and_equal_names_are_told_apart() {
        let part = |name: &str| Part {
            name: name.into(),
            functions: 1,
            converted: 0,
            review: 0,
            manual: 1,
            uses: Vec::new(),
        };
        let parts = [
            part("Web/Identity"),
            part("src/Infrastructure/Identity"),
            part("BlazorAdmin"),
        ];
        assert_eq!(part_name(&parts, 0), "Identity in Web");
        assert_eq!(part_name(&parts, 1), "Identity in Infrastructure");
        assert_eq!(part_name(&parts, 2), "Blazor Admin");
    }
}
