//! Tray icon in the desktop bar: click it to see the latest clips and copy one.

use crate::clipboard;
use crate::store::{self, Clip, Kind, Query, Store};
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};
use std::process::Command;

const SHOWN: usize = 12;

pub struct ClipoTray {
    clips: Vec<Clip>,
}

/// Menu labels treat `_` as a mnemonic marker, so double it.
fn label(c: &Clip) -> String {
    let pin = if c.pinned { "★ " } else { "" };
    let body = match c.kind {
        Kind::Image => format!("Image {}×{}", c.width, c.height),
        Kind::Text => {
            let line = c
                .text
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim();
            let short: String = line.chars().take(48).collect();
            if line.chars().count() > 48 {
                format!("{short}…")
            } else {
                short
            }
        }
    };
    format!("{pin}{body}").replace('_', "__")
}

impl ksni::Tray for ClipoTray {
    // A left click opens the menu, which is the quick view.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "clipo".into()
    }
    fn title(&self) -> String {
        "Clipo".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let png = include_bytes!("../pkgbuild/clipo.png");
        let Ok(image) = image::load_from_memory_with_format(png, image::ImageFormat::Png) else {
            return Vec::new();
        };
        let mut pixels = image.into_rgba8();
        let (width, height) = pixels.dimensions();
        for pixel in pixels.pixels_mut() {
            pixel.0.rotate_right(1); // The tray protocol expects ARGB instead of RGBA.
        }
        vec![ksni::Icon {
            width: width as i32,
            height: height as i32,
            data: pixels.into_raw(),
        }]
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: "Open Clipo".into(),
                activate: Box::new(|_| {
                    if let Ok(exe) = std::env::current_exe() {
                        if let Ok(mut child) = Command::new(exe).spawn() {
                            std::thread::spawn(move || {
                                let _ = child.wait();
                            });
                        }
                    }
                }),
                ..Default::default()
            }
            .into(),
        ];
        items.push(MenuItem::Separator);
        if self.clips.is_empty() {
            items.push(
                StandardItem {
                    label: "Nothing copied yet".into(),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
        }
        for (i, clip) in self.clips.iter().enumerate() {
            items.push(
                StandardItem {
                    label: label(clip),
                    activate: Box::new(move |this: &mut Self| {
                        if let Some(c) = this.clips.get(i) {
                            if let Err(e) = clipboard::copy(c) {
                                eprintln!("clipo: {e}");
                            }
                        }
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        items
    }
}

fn latest() -> Vec<Clip> {
    Store::open(&store::default_dir())
        .and_then(|s| s.list(&Query::default(), SHOWN))
        .unwrap_or_default()
}

/// Returns None when no tray host is running; the watcher keeps working without it.
pub fn start() -> Option<Handle<ClipoTray>> {
    match (ClipoTray { clips: latest() }).spawn() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("clipo: no tray available: {e}");
            None
        }
    }
}

pub fn refresh(handle: &Handle<ClipoTray>) {
    let clips = latest();
    handle.update(|t| t.clips = clips);
}
