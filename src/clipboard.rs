//! Puts a stored clip back on the Wayland clipboard through `wl-copy`.

use crate::store::{Clip, Kind};
use std::io::Write;
use std::process::{Command, Stdio};

pub fn copy(clip: &Clip) -> Result<(), String> {
    let (args, data): (&[&str], Vec<u8>) = match (&clip.kind, &clip.image) {
        (Kind::Image, Some(p)) => (
            &["--type", "image/png"],
            std::fs::read(p).map_err(|e| format!("Cannot read the image: {e}"))?,
        ),
        _ => (&[], clip.text.clone().into_bytes()),
    };
    let mut child = Command::new("wl-copy")
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("wl-copy is missing (install wl-clipboard): {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&data);
    }
    let _ = child.wait();
    Ok(())
}
