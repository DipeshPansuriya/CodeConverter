//! Look A: colours, fonts and the few shapes egui does not have.

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Margin, Response,
    RichText, Sense, Shadow, Stroke, Ui, Vec2, pos2, vec2,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub card: Color32,
    pub soft: Color32,
    pub fg: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub line_strong: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub accent_soft: Color32,
    pub warn: Color32,
    pub warn_soft: Color32,
    pub code: Color32,
    pub shadow: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const LIGHT: Palette = Palette {
    bg: rgb(0xf4f5fb),
    card: rgb(0xffffff),
    soft: rgb(0xeceefa),
    fg: rgb(0x161a2e),
    muted: rgb(0x50576f),
    line: rgb(0xdde0ee),
    line_strong: rgb(0x8389a6),
    accent: rgb(0x3d4fd9),
    on_accent: rgb(0xffffff),
    accent_soft: rgb(0xe7e9fd),
    warn: rgb(0x8a5300),
    warn_soft: rgb(0xfdf0d5),
    code: rgb(0xf7f8fd),
    shadow: Color32::from_rgba_premultiplied(3, 4, 9, 24),
};

pub const DARK: Palette = Palette {
    bg: rgb(0x121420),
    card: rgb(0x1b1e2e),
    soft: rgb(0x23273b),
    fg: rgb(0xeceefb),
    muted: rgb(0xaeb4cf),
    line: rgb(0x2e334a),
    line_strong: rgb(0x737a9b),
    accent: rgb(0x9aa8ff),
    on_accent: rgb(0x12152b),
    accent_soft: rgb(0x272d52),
    warn: rgb(0xf0bd5c),
    warn_soft: rgb(0x3a2d12),
    code: rgb(0x151827),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 90),
};

pub fn palette(ui: &Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

const OTHER_FONTS: &[&str] = &[
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    "C:\\Windows\\Fonts\\msgothic.ttc",
    "C:\\Windows\\Fonts\\malgun.ttf",
    "C:\\Windows\\Fonts\\msyh.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
];

/// The computer's own fonts: none is shipped with the tool.
pub fn fonts() -> Option<FontDefinitions> {
    let read = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let text = read(&[
        "/System/Library/Fonts/SFNS.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ])?;
    let mono = read(&[
        "/System/Library/Fonts/SFNSMono.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    ])
    .unwrap_or_else(|| text.clone());
    // Letters the system's text font does not have, from fonts already here.
    let others: Vec<Vec<u8>> = OTHER_FONTS
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .collect();
    let mut fonts = FontDefinitions::empty();
    for (name, bytes, family, other) in [
        ("text", text, FontFamily::Proportional, "mono"),
        ("mono", mono, FontFamily::Monospace, "text"),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_owned(bytes).into());
        fonts
            .families
            .insert(family, vec![name.into(), other.into()]);
    }
    for (at, bytes) in others.into_iter().enumerate() {
        let name = format!("other{at}");
        fonts
            .font_data
            .insert(name.clone(), FontData::from_owned(bytes).into());
        for family in fonts.families.values_mut() {
            family.push(name.clone());
        }
    }
    Some(fonts)
}

pub fn style(context: &egui::Context) {
    for (theme, p) in [(egui::Theme::Light, LIGHT), (egui::Theme::Dark, DARK)] {
        context.style_mut_of(theme, |style| {
            use egui::{FontId, TextStyle};
            style.text_styles = [
                (TextStyle::Small, FontId::proportional(13.0)),
                (TextStyle::Body, FontId::proportional(15.0)),
                (TextStyle::Button, FontId::proportional(15.0)),
                (TextStyle::Heading, FontId::proportional(30.0)),
                (TextStyle::Monospace, FontId::monospace(12.5)),
            ]
            .into();
            style.spacing.item_spacing = vec2(10.0, 8.0);
            style.spacing.button_padding = vec2(16.0, 9.0);
            style.spacing.interact_size.y = 32.0;
            let v = &mut style.visuals;
            v.panel_fill = p.bg;
            v.window_fill = p.card;
            v.extreme_bg_color = p.code;
            v.window_stroke = Stroke::new(1.0, p.line);
            v.override_text_color = None;
            v.hyperlink_color = p.accent;
            v.selection.bg_fill = p.accent_soft;
            v.selection.stroke = Stroke::new(2.0, p.accent);
            v.widgets.noninteractive.fg_stroke.color = p.fg;
            v.widgets.noninteractive.bg_stroke.color = p.line;
            for w in [
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                w.fg_stroke.color = p.fg;
                w.corner_radius = CornerRadius::same(10);
                w.bg_stroke = Stroke::new(1.0, p.line_strong);
                w.weak_bg_fill = p.card;
                w.bg_fill = p.card;
            }
            v.widgets.hovered.weak_bg_fill = p.soft;
            v.widgets.hovered.bg_stroke = Stroke::new(1.5, p.accent);
            v.widgets.active.weak_bg_fill = p.accent_soft;
            v.widgets.active.bg_stroke = Stroke::new(2.0, p.accent);
        });
    }
}

pub fn card_frame(p: Palette) -> Frame {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(16)
        .inner_margin(Margin::symmetric(18, 14))
        .shadow(Shadow {
            offset: [0, 6],
            blur: 22,
            spread: 0,
            color: p.shadow,
        })
}

/// A card as wide as the place it is in.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame(palette(ui))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).size(size).variation("wght", 700.0)
}

pub fn muted(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).color(palette(ui).muted)
}

pub fn primary(ui: &mut Ui, text: &str, big: bool) -> Response {
    let p = palette(ui);
    let size = if big { 19.0 } else { 15.0 };
    let button = egui::Button::new(bold(text, size).color(p.on_accent))
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .corner_radius(if big { 14 } else { 10 })
        .min_size(if big {
            vec2(170.0, 54.0)
        } else {
            vec2(0.0, 40.0)
        });
    let response = ui.add(button);
    focusable(ui, response)
}

pub fn secondary(ui: &mut Ui, text: &str) -> Response {
    let response = ui.add(egui::Button::new(text).min_size(vec2(0.0, 40.0)));
    focusable(ui, response)
}

/// Gives a control with the focus its ring, and brings it into view.
pub fn focusable(ui: &Ui, response: Response) -> Response {
    // Only inside a scrolling part: a request from outside one would move it.
    let scrolls = ui
        .stack()
        .iter()
        .any(|s| s.kind() == Some(egui::UiKind::ScrollArea));
    if response.gained_focus() && scrolls {
        response.scroll_to_me(None);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(3.0),
            12,
            Stroke::new(2.0, palette(ui).accent),
            egui::StrokeKind::Outside,
        );
    }
    response
}

#[derive(Clone, Copy)]
pub enum Icon {
    Arrow,
    Folder,
    Globe,
    Table,
    Code,
    Window,
    Check,
    Warn,
}

fn paint_icon(ui: &Ui, rect: egui::Rect, icon: Icon, color: Color32) {
    let at = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x / 24.0,
            rect.top() + rect.height() * y / 24.0,
        )
    };
    let stroke = Stroke::new(rect.width() / 11.0, color);
    let painter = ui.painter();
    let line = |points: &[(f32, f32)]| {
        painter.line(points.iter().map(|&(x, y)| at(x, y)).collect(), stroke);
    };
    match icon {
        Icon::Arrow => {
            line(&[(4.0, 12.0), (19.0, 12.0)]);
            line(&[(13.0, 6.0), (19.0, 12.0), (13.0, 18.0)]);
        }
        Icon::Folder => line(&[
            (3.0, 6.0),
            (9.0, 6.0),
            (11.0, 8.0),
            (21.0, 8.0),
            (21.0, 19.0),
            (3.0, 19.0),
            (3.0, 6.0),
        ]),
        Icon::Globe => {
            painter.circle_stroke(at(12.0, 12.0), rect.width() * 0.37, stroke);
            line(&[(3.0, 12.0), (21.0, 12.0)]);
            line(&[
                (12.0, 3.0),
                (8.0, 8.0),
                (8.0, 16.0),
                (12.0, 21.0),
                (16.0, 16.0),
                (16.0, 8.0),
                (12.0, 3.0),
            ]);
        }
        Icon::Table => {
            line(&[
                (4.0, 5.0),
                (20.0, 5.0),
                (20.0, 19.0),
                (4.0, 19.0),
                (4.0, 5.0),
            ]);
            line(&[(4.0, 10.0), (20.0, 10.0)]);
            line(&[(10.0, 10.0), (10.0, 19.0)]);
        }
        Icon::Code => {
            line(&[(8.0, 7.0), (3.0, 12.0), (8.0, 17.0)]);
            line(&[(16.0, 7.0), (21.0, 12.0), (16.0, 17.0)]);
        }
        Icon::Window => {
            line(&[
                (4.0, 5.0),
                (20.0, 5.0),
                (20.0, 19.0),
                (4.0, 19.0),
                (4.0, 5.0),
            ]);
            line(&[(4.0, 9.0), (20.0, 9.0)]);
        }
        Icon::Check => line(&[(4.0, 12.5), (9.0, 17.5), (20.0, 6.5)]),
        Icon::Warn => {
            line(&[(12.0, 4.0), (21.0, 20.0), (3.0, 20.0), (12.0, 4.0)]);
            line(&[(12.0, 10.0), (12.0, 14.0)]);
            painter.circle_filled(at(12.0, 17.0), rect.width() / 18.0, color);
        }
    }
}

/// An icon on a rounded tile. Decoration: the words beside it carry the meaning.
pub fn tile(ui: &mut Ui, icon: Icon, size: f32, back: Color32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect_filled(rect, size * 0.3, back);
    paint_icon(ui, rect.shrink(size * 0.22), icon, color);
    response
}

/// One circle for each web address: filled for the old app, filled in the
/// accent colour for what the new app answers, an empty ring for the rest.
pub fn dots(ui: &mut Ui, total: usize, filled: usize, color: Color32, said: &str) {
    const STEP: f32 = 17.0;
    let shown = total.min(120);
    let width = ui.available_width();
    let per_row = ((width / STEP) as usize).clamp(1, 13);
    let rows = shown.div_ceil(per_row).max(1);
    let (rect, response) = ui.allocate_exact_size(vec2(width, rows as f32 * STEP), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said));
    let left = rect.center().x - per_row.min(shown) as f32 * STEP / 2.0;
    let ring = Stroke::new(1.5, palette(ui).line_strong);
    for i in 0..shown {
        let centre = pos2(
            left + (i % per_row) as f32 * STEP + STEP / 2.0,
            rect.top() + (i / per_row) as f32 * STEP + STEP / 2.0,
        );
        if i < filled {
            ui.painter().circle_filled(centre, 7.0, color);
        } else {
            ui.painter().circle_stroke(centre, 6.0, ring);
        }
    }
}

/// How much of a part is converted. The words beside it say the number.
pub fn bar(ui: &mut Ui, share: f32) {
    let p = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 4, p.soft);
    if share > 0.0 {
        let mut filled = rect;
        filled.set_width((rect.width() * share.min(1.0)).max(8.0));
        ui.painter().rect_filled(filled, 4, p.accent);
    }
}

/// Converted, to check and left, as parts of one bar. The words beside it say
/// the numbers.
pub fn three(ui: &mut Ui, parts: [usize; 3], colors: [Color32; 3]) {
    let p = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    ui.painter().rect_filled(rect, 5, p.soft);
    let total: usize = parts.iter().sum();
    let shown: Vec<(f32, Color32)> = parts
        .into_iter()
        .zip(colors)
        .filter(|(n, _)| *n > 0)
        .map(|(n, color)| ((rect.width() * n as f32 / total as f32).max(8.0), color))
        .collect();
    // A small part is widened to be seen; all of them then share the width.
    let scale = rect.width() / shown.iter().map(|s| s.0).sum::<f32>();
    let mut left = rect.left();
    for (at, (width, color)) in shown.iter().enumerate() {
        let gap = if at + 1 < shown.len() { 2.0 } else { 0.0 };
        let part = egui::Rect::from_min_size(
            pos2(left, rect.top()),
            vec2(width * scale - gap, rect.height()),
        );
        ui.painter().rect_filled(part, 5, *color);
        left += width * scale;
    }
}

/// The dot that says which part of the bar a label is of.
pub fn key(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 6.0, color);
}

/// One of the four places in the header: a number, or a tick once passed.
pub fn step(ui: &mut Ui, number: usize, name: &str, past: bool, now: bool) {
    let p = palette(ui);
    Frame::new()
        .fill(if now { p.accent_soft } else { p.bg })
        .corner_radius(20)
        .inner_margin(Margin {
            left: 5,
            right: 12,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            let c = rect.center();
            if past || now {
                ui.painter().circle_filled(c, 11.0, p.accent);
            } else {
                ui.painter()
                    .circle_stroke(c, 10.0, Stroke::new(1.5, p.line_strong));
            }
            if past {
                paint_icon(ui, rect.shrink(4.0), Icon::Check, p.on_accent);
            } else {
                ui.painter().text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    number.to_string(),
                    egui::FontId::proportional(12.0),
                    if now { p.on_accent } else { p.muted },
                );
            }
            let text = if now {
                bold(name, 14.0).color(p.fg)
            } else {
                RichText::new(name).size(14.0).color(p.muted)
            };
            let said = if now {
                format!("{name}, current step")
            } else if past {
                format!("{name}, done")
            } else {
                name.to_owned()
            };
            let label = ui.label(text);
            ui.ctx()
                .accesskit_node_builder(label.id, |n| n.set_value(said));
        });
}

/// The steps of a run, as joined circles. `now` counts from 0.
pub fn journey(ui: &mut Ui, steps: &[&str], now: usize) {
    let p = palette(ui);
    let width = ui.available_width();
    let each = width / steps.len() as f32;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 66.0), Sense::hover());
    let said = format!("Step {} of {}: {}", now + 1, steps.len(), steps[now]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    let painter = ui.painter();
    let centre = |i: usize| pos2(rect.left() + each * (i as f32 + 0.5), rect.top() + 24.0);
    for i in 1..steps.len() {
        let color = if i <= now { p.accent } else { p.line };
        painter.line_segment([centre(i - 1), centre(i)], Stroke::new(3.0, color));
    }
    let time = ui.input(|i| i.time) as f32;
    for (i, name) in steps.iter().enumerate() {
        let c = centre(i);
        if i == now {
            // A slow pulse: something is happening.
            let grow = (time * 2.0).sin() * 2.0 + 4.0;
            painter.circle_filled(c, 18.0 + grow, p.accent_soft);
        }
        if i <= now {
            painter.circle_filled(c, 18.0, p.accent);
        } else {
            painter.circle(c, 17.0, p.card, Stroke::new(2.0, p.line_strong));
        }
        let ink = if i <= now { p.on_accent } else { p.muted };
        if i < now {
            let area = egui::Rect::from_center_size(c, Vec2::splat(18.0));
            paint_icon(ui, area, Icon::Check, ink);
        } else {
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                egui::FontId::proportional(14.0),
                ink,
            );
        }
        painter.text(
            pos2(c.x, rect.bottom()),
            egui::Align2::CENTER_BOTTOM,
            *name,
            egui::FontId::proportional(13.5),
            if i == now { p.fg } else { p.muted },
        );
    }
}
