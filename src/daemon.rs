//! Background watcher. `wl-paste --watch` runs `clipo store` on every clipboard
//! change, so history is captured even while the window is closed.

use crate::store::{self, Store};
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

pub fn run() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let spawn = |mime: &'static str, flag: &'static str| {
        let exe = exe.clone();
        thread::spawn(move || loop {
            // wl-paste exits when the compositor restarts, so keep relaunching it.
            let status = Command::new("wl-paste")
                .args(["--type", mime, "--watch"])
                .arg(&exe)
                .args(["store", flag])
                .status();
            if let Err(e) = status {
                eprintln!("clipo: cannot run wl-paste (install wl-clipboard): {e}");
            }
            thread::sleep(Duration::from_secs(2));
        })
    };
    let _watchers = [spawn("text", "--text"), spawn("image/png", "--image")];

    // The tray menu shows the latest clips, so rebuild it when the history changes.
    let tray = crate::tray::start();
    let store = Store::open(&store::default_dir()).map_err(|e| e.to_string())?;
    let mut seen = -1;
    loop {
        let version = store.data_version();
        if version != seen {
            seen = version;
            if let Some(t) = &tray {
                crate::tray::refresh(t);
            }
        }
        thread::sleep(Duration::from_millis(700));
    }
}

/// Called by wl-paste with the clipboard on stdin.
pub fn store_stdin(image: bool) -> Result<(), String> {
    if is_secret() {
        return Ok(());
    }
    let limit = if image { store::MAX_IMAGE_BYTES } else { store::MAX_TEXT_BYTES } as u64;
    let mut data = Vec::new();
    std::io::stdin()
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    let st = Store::open(&store::default_dir()).map_err(|e| e.to_string())?;
    let res = if image {
        st.add_image(&data)
    } else {
        st.add_text(&String::from_utf8_lossy(&data))
    };
    res.map(|_| ()).map_err(|e| e.to_string())
}

/// Password managers mark what they copy; never record those.
fn is_secret() -> bool {
    Command::new("wl-paste")
        .arg("--list-types")
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("x-kde-passwordManagerHint"))
        .unwrap_or(false)
}
