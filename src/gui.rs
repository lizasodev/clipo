//! The window: search, browse, and put a clip back on the clipboard.

use crate::store::{self, Clip, Kind, Query, Store};
use eframe::egui::{self, Color32, Key, RichText};
use std::process::Command;
use std::time::{Duration, Instant};

const LOGO: &[u8] = include_bytes!("../pkgbuild/clipo.png");

pub fn run() -> Result<(), String> {
    let image = image::load_from_memory_with_format(LOGO, image::ImageFormat::Png)
        .map_err(|e| format!("Cannot load Clipo icon: {e}"))?
        .into_rgba8();
    let (width, height) = image.dimensions();
    let icon = egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    };
    let store = Store::open(&store::default_dir()).map_err(|e| e.to_string())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 720.0])
            .with_min_inner_size([640.0, 380.0])
            .with_title("Clipo")
            .with_icon(icon)
            .with_app_id("clipo"),
        ..Default::default()
    };
    eframe::run_native(
        "clipo",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(App::new(store)))
        }),
    )
    .map_err(|e| e.to_string())
}

struct App {
    store: Store,
    clips: Vec<Clip>,
    query: Query,
    range: Range,
    selected: usize,
    version: i64,
    error: Option<String>,
    help: bool,
    confirm_clear: bool,
    focus_search: bool,
    scroll_to_selected: bool,
    accent: Color32,
    daemon_active: bool,
    last_slow_check: Instant,
}

impl App {
    fn new(store: Store) -> App {
        let mut app = App {
            store,
            clips: vec![],
            query: Query::default(),
            range: Range::Any,
            selected: 0,
            version: -1,
            error: None,
            help: false,
            confirm_clear: false,
            focus_search: false,
            scroll_to_selected: false,
            accent: accent(),
            daemon_active: true,
            last_slow_check: Instant::now() - Duration::from_secs(60),
        };
        app.reload();
        app
    }

    fn reload(&mut self) {
        let selected_id = self.clips.get(self.selected).map(|clip| clip.id);
        match self.store.list(&self.query_now(), 1000) {
            Ok(c) => self.clips = c,
            Err(e) => self.error = Some(format!("Cannot read history: {e}")),
        }
        self.version = self.store.data_version();
        self.selected = self
            .clips
            .iter()
            .position(|clip| Some(clip.id) == selected_id)
            .unwrap_or_else(|| self.selected.min(self.clips.len().saturating_sub(1)));
    }

    /// Puts the clip back on the clipboard; returns whether it worked.
    fn copy(&mut self, clip: &Clip) -> bool {
        match crate::clipboard::copy(clip) {
            Ok(()) => true,
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    /// The query with the date range resolved against the current time.
    fn query_now(&self) -> Query {
        Query {
            since_ms: self.range.since_ms(),
            ..self.query.clone()
        }
    }

    fn selected_clip(&self) -> Option<Clip> {
        self.clips.get(self.selected).cloned()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Range {
    Any,
    Today,
    Week,
    Month,
}

impl Range {
    fn label(self) -> &'static str {
        match self {
            Range::Any => "Any time",
            Range::Today => "Today",
            Range::Week => "7 days",
            Range::Month => "30 days",
        }
    }

    fn since_ms(self) -> Option<i64> {
        use chrono::{Duration as D, Local, TimeZone};
        let midnight = Local::now().date_naive().and_hms_opt(0, 0, 0)?;
        let midnight = Local.from_local_datetime(&midnight).earliest()?;
        match self {
            Range::Any => None,
            Range::Today => Some(midnight.timestamp_millis()),
            Range::Week => Some((midnight - D::days(6)).timestamp_millis()),
            Range::Month => Some((midnight - D::days(29)).timestamp_millis()),
        }
    }
}

fn full_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

/// The Omarchy theme accent, so the window follows theme changes.
fn accent() -> Color32 {
    let path = dirs::home_dir()
        .map(|h| h.join(".local/state/omarchy/current/theme/colors.toml"))
        .unwrap_or_default();
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                let (k, v) = l.split_once('=')?;
                if k.trim() != "accent" {
                    return None;
                }
                let hex = v.trim().trim_matches(['"', '\'']).trim_start_matches('#');
                let n = u32::from_str_radix(hex, 16).ok()?;
                Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
            })
        })
        .unwrap_or(Color32::from_rgb(0xFF, 0xD6, 0x0A))
}

fn ago(created_ms: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let s = ((now - created_ms) / 1000).max(0);
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86400),
    }
}

const BACKGROUND: Color32 = Color32::from_rgb(18, 19, 24);
const SURFACE: Color32 = Color32::from_rgb(24, 26, 33);
const CARD: Color32 = Color32::from_rgb(32, 35, 44);
const BORDER: Color32 = Color32::from_rgb(48, 52, 64);
const TEXT: Color32 = Color32::from_rgb(235, 238, 246);
const MUTED: Color32 = Color32::from_rgb(164, 173, 191);

fn chip(ui: &mut egui::Ui, active: bool, label: &str, accent: Color32) -> egui::Response {
    let fill = if active {
        CARD.lerp_to_gamma(accent, 0.20)
    } else {
        CARD
    };
    ui.add(
        egui::Button::new(label)
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, if active { accent } else { BORDER }))
            .min_size(egui::vec2(0.0, 27.0)),
    )
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // New clips arrive from the daemon, so poll the database version.
        ctx.request_repaint_after(Duration::from_millis(500));
        if self.store.data_version() != self.version {
            self.reload();
        }
        if self.last_slow_check.elapsed() > Duration::from_secs(3) {
            self.last_slow_check = Instant::now();
            self.accent = accent();
            self.daemon_active = Command::new("systemctl")
                .args(["--user", "is-active", "--quiet", "clipo.service"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            // "Today" moves past midnight, so refresh the range now and then.
            self.reload();
        }

        let mut visuals = egui::Visuals::dark();
        visuals.override_text_color = Some(TEXT);
        visuals.weak_text_color = Some(MUTED);
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = SURFACE;
        visuals.extreme_bg_color = BACKGROUND;
        visuals.selection.bg_fill = CARD.lerp_to_gamma(self.accent, 0.25);
        visuals.selection.stroke.color = TEXT;
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            widget.corner_radius = 8.into();
            widget.bg_fill = CARD;
            widget.weak_bg_fill = CARD;
            widget.bg_stroke.color = BORDER;
        }
        visuals.widgets.hovered.weak_bg_fill = BORDER;
        visuals.widgets.active.bg_stroke.color = self.accent;
        ctx.set_visuals(visuals);

        let typing = ctx.egui_wants_keyboard_input();
        let mut copy_selected = false;
        let mut delete_selected = false;
        let mut toggle_pin = false;
        let (escape, mut quit) = ctx.input(|i| {
            (
                i.key_pressed(Key::Escape),
                i.modifiers.ctrl && i.key_pressed(Key::W),
            )
        });
        if escape {
            if self.confirm_clear {
                self.confirm_clear = false;
            } else if self.help {
                self.help = false;
            } else {
                quit = true;
            }
        }
        let mut refilter = false;

        if !typing {
            ctx.input(|i| {
                let n = self.clips.len();
                if (i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::J)) && self.selected + 1 < n
                {
                    self.selected += 1;
                    self.scroll_to_selected = true;
                }
                if (i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::K)) && self.selected > 0 {
                    self.selected -= 1;
                    self.scroll_to_selected = true;
                }
                copy_selected |= i.key_pressed(Key::Enter) || i.key_pressed(Key::Space);
                let clear = i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::Delete);
                delete_selected |= !clear && (i.key_pressed(Key::Delete) || i.key_pressed(Key::X));
                toggle_pin |= i.key_pressed(Key::P);
                quit |= i.key_pressed(Key::Q);
                if i.key_pressed(Key::Slash) && !i.modifiers.shift {
                    self.focus_search = true;
                }
                if i.key_pressed(Key::Questionmark)
                    || (i.key_pressed(Key::Slash) && i.modifiers.shift)
                {
                    self.help = !self.help;
                }
                if clear {
                    self.confirm_clear = true;
                }
            });
        }

        egui::Panel::top("top")
            .frame(egui::Frame::new().fill(SURFACE).inner_margin(16))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(7.0, 8.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::from_bytes("bytes://clipo.png", LOGO)
                            .fit_to_exact_size(egui::vec2(36.0, 36.0)),
                    );
                    ui.add_space(3.0);
                    ui.label(RichText::new("Clipo").size(25.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        quit |= ui
                            .add_sized(
                                [78.0, 30.0],
                                egui::Button::new(RichText::new("×  Close").strong()),
                            )
                            .on_hover_text("Esc or Ctrl+W")
                            .clicked();
                        self.help ^= ui
                            .add_sized([34.0, 30.0], egui::Button::new("?"))
                            .on_hover_text("Keyboard shortcuts")
                            .clicked();
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Search").strong());
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.query.text)
                            .hint_text("Find text or images…   /")
                            .margin(egui::Margin::symmetric(12, 9))
                            .desired_width(ui.available_width()),
                    );
                    if self.focus_search {
                        search.request_focus();
                        self.focus_search = false;
                    }
                    refilter |= search.changed();
                    // Enter in the search box copies the selected match.
                    if search.lost_focus() {
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            copy_selected = true;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let all = self.query.kind.is_none() && !self.query.pinned_only;
                    if chip(ui, all, "All", self.accent).clicked() {
                        self.query.kind = None;
                        self.query.pinned_only = false;
                        refilter = true;
                    }
                    if chip(ui, self.query.pinned_only, "Pinned", self.accent).clicked() {
                        self.query.pinned_only = !self.query.pinned_only;
                        refilter = true;
                    }
                    if chip(ui, self.query.kind == Some(Kind::Text), "Text", self.accent).clicked()
                    {
                        self.query.kind = if self.query.kind == Some(Kind::Text) {
                            None
                        } else {
                            Some(Kind::Text)
                        };
                        refilter = true;
                    }
                    if chip(
                        ui,
                        self.query.kind == Some(Kind::Image),
                        "Images",
                        self.accent,
                    )
                    .clicked()
                    {
                        self.query.kind = if self.query.kind == Some(Kind::Image) {
                            None
                        } else {
                            Some(Kind::Image)
                        };
                        refilter = true;
                    }
                    ui.separator();
                    let previous_range = self.range;
                    egui::ComboBox::from_id_salt("date_filter")
                        .selected_text(self.range.label())
                        .width(104.0)
                        .show_ui(ui, |ui| {
                            for range in [Range::Any, Range::Today, Range::Week, Range::Month] {
                                ui.selectable_value(&mut self.range, range, range.label());
                            }
                        });
                    refilter |= self.range != previous_range;
                });
                if !self.daemon_active {
                    ui.colored_label(
                        Color32::from_rgb(0xff, 0x8a, 0x65),
                        "The background watcher is not running, so new copies are not saved. \
                     Run: systemctl --user enable --now clipo.service",
                    );
                }
                if let Some(e) = &self.error {
                    ui.colored_label(Color32::from_rgb(0xff, 0x6b, 0x6b), e);
                }
                ui.add_space(6.0);
            });

        egui::Panel::bottom("keyboard_hints")
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(16, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (key, action) in [("↑ ↓", "Navigate"), ("Enter", "Copy"), ("/", "Search")]
                    {
                        egui::Frame::new()
                            .fill(CARD)
                            .corner_radius(4)
                            .inner_margin(egui::Margin::symmetric(5, 2))
                            .show(ui, |ui| {
                                ui.monospace(key);
                            });
                        ui.label(RichText::new(action).weak().small());
                        ui.add_space(9.0);
                    }
                });
            });

        // The full clip, so long text and big images can be read before copying.
        let detail_width = ui.available_width() * 0.52;
        let selected = self.clips.get(self.selected);
        egui::Panel::right("detail")
            .exact_size(detail_width)
            .frame(egui::Frame::new().fill(SURFACE).inner_margin(16))
            .show(ui, |ui| {
                ui.label(RichText::new("Preview").size(17.0).strong());
                let Some(clip) = selected else {
                    ui.label(RichText::new("Select a clip to see it here").weak());
                    return;
                };
                let format = match clip.kind {
                    Kind::Image => format!("Image · {} × {}", clip.width, clip.height),
                    Kind::Text => format!("Text · {} characters", clip.text.chars().count()),
                };
                ui.label(
                    RichText::new(format!("{format}  ·  {}", full_date(clip.created_ms))).weak(),
                );

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Copy").strong().color(BACKGROUND))
                                .fill(Color32::from_rgb(174, 186, 255))
                                .min_size(egui::vec2(76.0, 30.0)),
                        )
                        .on_hover_text("Enter")
                        .clicked()
                    {
                        copy_selected = true;
                    }
                    let pin_label = if clip.pinned {
                        "Unpin  (P)"
                    } else {
                        "Pin  (P)"
                    };
                    if ui.button(pin_label).clicked() {
                        toggle_pin = true;
                    }
                    if ui.button("Delete  (X)").clicked() {
                        delete_selected = true;
                    }
                });
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .id_salt(clip.id)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .fill(BACKGROUND)
                            .corner_radius(10)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                match (&clip.kind, &clip.image) {
                                    (Kind::Image, Some(p)) => {
                                        ui.add(
                                            egui::Image::new(format!("file://{}", p.display()))
                                                .max_width(ui.available_width())
                                                .corner_radius(6),
                                        );
                                    }
                                    _ => {
                                        ui.add(
                                            egui::Label::new(RichText::new(&clip.text).monospace())
                                                .wrap(),
                                        );
                                    }
                                }
                            });
                    });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BACKGROUND).inner_margin(16))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("History").size(17.0).strong());
                    ui.label(RichText::new(format!("{} clips", self.clips.len())).weak());
                });
                ui.add_space(8.0);
                if self.clips.is_empty() {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Nothing here").heading());
                        ui.label("Nothing matches, or nothing has been copied yet.");
                    });
                }
                let mut clicked = None;
                let mut double_clicked = None;
                let mut pin_clicked = None;
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        for (i, clip) in self.clips.iter().enumerate() {
                            let selected = i == self.selected;
                            let fill = if selected {
                                CARD.lerp_to_gamma(self.accent, 0.12)
                            } else {
                                CARD
                            };
                            let frame = egui::Frame::new()
                                .fill(fill)
                                .corner_radius(10)
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .stroke(if selected {
                                    egui::Stroke::new(1.0, self.accent)
                                } else {
                                    egui::Stroke::new(1.0, BORDER)
                                });
                            let resp = frame
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let meta = match clip.kind {
                                            Kind::Image => "Image",
                                            Kind::Text => "Text",
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{meta} · {}",
                                                ago(clip.created_ms)
                                            ))
                                            .weak()
                                            .small(),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let (label, color) = if clip.pinned {
                                                    ("★ Pinned", TEXT)
                                                } else {
                                                    ("Pin", MUTED)
                                                };
                                                if ui
                                                    .small_button(RichText::new(label).color(color))
                                                    .clicked()
                                                {
                                                    pin_clicked = Some((i, clip.id, !clip.pinned));
                                                }
                                            },
                                        );
                                    });
                                    match (&clip.kind, &clip.image) {
                                        (Kind::Image, Some(path)) => {
                                            ui.horizontal(|ui| {
                                                ui.add(
                                                    egui::Image::new(format!(
                                                        "file://{}",
                                                        path.display()
                                                    ))
                                                    .max_size(egui::vec2(84.0, 42.0))
                                                    .corner_radius(5),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} × {}",
                                                        clip.width, clip.height
                                                    ))
                                                    .weak(),
                                                );
                                            });
                                        }
                                        _ => {
                                            let preview = clip
                                                .text
                                                .lines()
                                                .find(|line| !line.trim().is_empty())
                                                .unwrap_or_default()
                                                .trim();
                                            ui.add(
                                                egui::Label::new(RichText::new(preview).size(15.0))
                                                    .truncate(),
                                            );
                                        }
                                    }
                                })
                                .response
                                .interact(egui::Sense::click());
                            if selected && self.scroll_to_selected {
                                resp.scroll_to_me(None);
                                self.scroll_to_selected = false;
                            }
                            if resp.double_clicked() {
                                double_clicked = Some(i);
                            } else if resp.clicked() {
                                clicked = Some(i);
                            }
                            ui.add_space(6.0);
                        }
                    });
                // A click only selects, so the clip can be read in the side panel;
                // a double click copies it and closes.
                if let Some((i, id, pinned)) = pin_clicked {
                    self.selected = i;
                    let _ = self.store.set_pinned(id, pinned);
                    refilter = true;
                } else if let Some(i) = double_clicked {
                    self.selected = i;
                    copy_selected = true;
                } else if let Some(i) = clicked {
                    self.selected = i;
                }
            });

        if self.help {
            egui::Window::new("Shortcuts")
                .collapsible(false)
                .show(&ctx, |ui| {
                    for (k, d) in [
                        ("Click", "select and read the clip"),
                        ("Double click / Enter / Space", "copy the clip and close"),
                        ("↑ ↓  or  j k", "move"),
                        ("/", "search"),
                        ("P", "pin or unpin (pinned stay on top, never expire)"),
                        ("Delete / X", "remove the clip"),
                        ("Ctrl+Shift+Delete", "clear all unpinned clips"),
                        ("?", "this help"),
                        ("Q / Esc / Ctrl+W", "quit"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.monospace(k);
                            ui.label(d);
                        });
                    }
                });
        }

        if self.confirm_clear {
            egui::Window::new("Clear history?")
                .collapsible(false)
                .show(&ctx, |ui| {
                    ui.label("Every unpinned clip will be deleted.");
                    ui.horizontal(|ui| {
                        if ui.button("Clear").clicked() {
                            if let Err(e) = self.store.clear() {
                                self.error = Some(e.to_string());
                            }
                            self.confirm_clear = false;
                            refilter = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_clear = false;
                        }
                    });
                });
        }

        if copy_selected {
            if let Some(c) = self.selected_clip() {
                if self.copy(&c) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if delete_selected {
            if let Some(c) = self.selected_clip() {
                if let Err(e) = self.store.delete(c.id) {
                    self.error = Some(e.to_string());
                }
                refilter = true;
            }
        }
        if toggle_pin {
            if let Some(c) = self.selected_clip() {
                let _ = self.store.set_pinned(c.id, !c.pinned);
                refilter = true;
            }
        }
        if refilter {
            self.reload();
        }
        if quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
