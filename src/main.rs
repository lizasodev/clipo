//! clipo: a clipboard history that survives reboots.

mod clipboard;
mod daemon;
mod gui;
mod store;
mod tray;

use std::process::ExitCode;

const USAGE: &str = "clipo — clipboard history\n\
\n\
  clipo              open the window\n\
  clipo daemon       watch the clipboard (run by clipo.service)\n\
  clipo list         print stored text clips\n\
  clipo delete <id>  delete one clip\n\
  clipo clear        delete every unpinned clip\n";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None | Some("open") => gui::run(),
        Some("daemon") => daemon::run(),
        Some("store") => daemon::store_stdin(args.get(1).map(String::as_str) == Some("--image")),
        Some("list") => store::Store::open(&store::default_dir())
            .and_then(|s| s.list(&store::Query::default(), 10_000))
            .map(|clips| {
                for c in clips {
                    match c.image {
                        Some(p) => println!("{}\t[image {}x{}] {}", c.id, c.width, c.height, p.display()),
                        None => println!("{}\t{}", c.id, c.text.replace('\n', "⏎")),
                    }
                }
            })
            .map_err(|e| e.to_string()),
        Some("delete") => args
            .get(1)
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or_else(|| "usage: clipo delete <id>".to_string())
            .and_then(|id| {
                store::Store::open(&store::default_dir())
                    .and_then(|s| s.delete(id))
                    .map_err(|e| e.to_string())
            }),
        Some("clear") => store::Store::open(&store::default_dir())
            .and_then(|s| s.clear())
            .map_err(|e| e.to_string()),
        Some("-h" | "--help" | "help") => {
            print!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command '{other}'\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clipo: {e}");
            ExitCode::FAILURE
        }
    }
}
