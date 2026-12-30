mod assets;
mod cli;
mod input;
mod shell;
mod ui;

use affogato_gpui::store::Store;
use anyhow::Result;
use gpui::*;
use std::path::PathBuf;

/// Prints GPUI's warnings, such as a missing graphics driver, to the terminal.
struct StderrLog;
impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::max_level()
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {}
}

fn data_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("AFFOGATO_DATA_DIR") {
        return path.into();
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("HOME must be set")).join(".local/share")
        });
    base.join("affogato-gpui")
}

fn main() -> Result<()> {
    let verbose = std::env::var_os("AFFOGATO_LOG").is_some();
    if log::set_logger(&StderrLog).is_ok() {
        log::set_max_level(if verbose {
            log::LevelFilter::Info
        } else {
            log::LevelFilter::Warn
        });
    }
    let asked: Vec<_> = std::env::args().skip(1).collect();
    let root = data_dir();
    if let Some(done) = cli::run(&asked, root.clone())? {
        // A reader that has gone, such as `head`, isn't a failure.
        let _ = std::io::Write::write_all(&mut std::io::stdout(), done.as_bytes());
        return Ok(());
    }
    let has = |flag: &str| asked.iter().any(|a| a == flag);
    let hidden = has("--hidden");
    let ask = if has("--add") {
        shell::Ask::AddTask
    } else {
        shell::Ask::Open
    };
    let Some(instance) = shell::claim(&root, (!hidden).then_some(ask))? else {
        return Ok(());
    };
    let store = Store::open(root)?;
    gpui_platform::application()
        .with_assets(assets::Assets)
        // Closing the window can leave the app in the top bar; `shell` decides.
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut gpui::App| {
            if let Err(e) = cx.text_system().add_fonts(assets::fonts()) {
                eprintln!("Could not load the bundled fonts: {e:#}");
            }
            input::bind_keys(cx);
            ui::bind_keys(cx);
            shell::start(store, instance, hidden, ask, cx);
            if !hidden {
                cx.activate(true);
            }
        });
    Ok(())
}
