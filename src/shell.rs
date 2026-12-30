//! What lives outside the window: the icon in the top bar, the single running copy, and
//! starting at login.
use crate::ui::AppView;
use affogato_gpui::store::Store;
use anyhow::{Context as _, Result, bail};
use futures_channel::mpsc;
use gpui::*;
use std::{
    fs::{self, File, TryLockError},
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const APP_ID: &str = "dev.affogato.desktop";

/// Something asked for from outside the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Open,
    AddTask,
    /// Something was added from the command line.
    Reload,
    Quit,
}

impl Ask {
    fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::AddTask => "add",
            Self::Reload => "reload",
            Self::Quit => "quit",
        }
    }
    fn from_name(name: &str) -> Option<Self> {
        [Self::Open, Self::AddTask, Self::Reload, Self::Quit]
            .into_iter()
            .find(|a| a.name() == name)
    }
}

type Asks = mpsc::UnboundedSender<Ask>;

// ── one running copy ──

/// Holds the data folder for this copy. Two copies would show each other's stale data.
pub struct Instance {
    _lock: File,
    listener: Option<UnixListener>,
}

/// Takes the data folder, or hands `ask` to the copy that already has it.
pub fn claim(root: &Path, ask: Option<Ask>) -> Result<Option<Instance>> {
    fs::create_dir_all(root)?;
    let lock = File::create(root.join("affogato.lock"))?;
    let socket = root.join("affogato.sock");
    match lock.try_lock() {
        Ok(()) => {
            // Left behind by a copy that has ended, since the lock was free.
            let _ = fs::remove_file(&socket);
            let listener = UnixListener::bind(&socket)
                .inspect_err(|e| log::warn!("Opening Affogato again won't show this window: {e}"))
                .ok();
            Ok(Some(Instance {
                _lock: lock,
                listener,
            }))
        }
        Err(TryLockError::WouldBlock) => {
            if let Some(ask) = ask {
                hand_over(&socket, ask)?;
            }
            Ok(None)
        }
        Err(TryLockError::Error(e)) => Err(e).context("Couldn't lock the data folder"),
    }
}

/// Tells a running copy, if there is one. Without it there is nothing to do.
pub fn tell(root: &Path, ask: Ask) {
    if let Ok(mut stream) = UnixStream::connect(root.join("affogato.sock")) {
        let _ = stream.write_all(ask.name().as_bytes());
    }
}

fn hand_over(socket: &Path, ask: Ask) -> Result<()> {
    // The other copy may be only just starting.
    for _ in 0..20 {
        if let Ok(mut stream) = UnixStream::connect(socket) {
            stream.write_all(ask.name().as_bytes())?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!("Affogato is already running, but it isn't answering.")
}

fn listen(listener: UnixListener, asks: Asks) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        let mut name = String::new();
        if stream.take(16).read_to_string(&mut name).is_ok()
            && let Some(ask) = Ask::from_name(&name)
            && asks.unbounded_send(ask).is_err()
        {
            return;
        }
    }
}

// ── the icon ──

struct Tray {
    asks: Asks,
    /// The most urgent things on the board.
    top: Vec<String>,
    icon: ksni::Icon,
    host: Arc<AtomicBool>,
}

impl Tray {
    fn item(label: impl Into<String>, ask: Ask) -> ksni::MenuItem<Self> {
        ksni::menu::StandardItem {
            // An underscore would mark a shortcut letter.
            label: label.into().replace('_', "__"),
            activate: Box::new(move |tray: &mut Self, _| {
                let _ = tray.asks.unbounded_send(ask);
            }),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        APP_ID.into()
    }
    fn title(&self) -> String {
        "Affogato".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        let _ = self.asks.unbounded_send(Ask::Open);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let mut menu = vec![
            Self::item("Open Affogato", Ask::Open),
            Self::item("Add a task", Ask::AddTask),
            ksni::MenuItem::Separator,
        ];
        if !self.top.is_empty() {
            menu.extend(self.top.iter().map(|t| Self::item(t, Ask::Open)));
            menu.push(ksni::MenuItem::Separator);
        }
        menu.push(Self::item("Quit", Ask::Quit));
        menu
    }
    fn tray_unavailable(&self, _reason: ksni::Error) -> bool {
        self.host.store(false, Ordering::Relaxed);
        true
    }
    fn tray_available(&self) {
        self.host.store(true, Ordering::Relaxed);
    }
}

fn icon() -> Result<ksni::Icon> {
    let image = image::load_from_memory(include_bytes!("../assets/tray.png"))?.into_rgba8();
    let (width, height) = image.dimensions();
    let mut data = image.into_vec();
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1); // RGBA to ARGB
    }
    Ok(ksni::Icon {
        width: width as i32,
        height: height as i32,
        data,
    })
}

/// Runs the icon until the app ends. Its calls wait on the desktop, so it has its own thread.
fn run_icon(asks: Asks, tops: std::sync::mpsc::Receiver<Vec<String>>, shown: Arc<Shown>) {
    use ksni::blocking::TrayMethods;
    let tray = icon().map(|icon| Tray {
        asks,
        top: vec![],
        icon,
        host: shown.host.clone(),
    });
    // At login this can start before the desktop is ready, so it keeps waiting for one.
    let handle = tray.and_then(|t| Ok(t.assume_sni_available(true).spawn()?));
    match handle {
        Ok(handle) => {
            shown.running.store(true, Ordering::Relaxed);
            for top in tops {
                handle.update(|tray| tray.top = top);
            }
        }
        Err(e) => log::warn!("No icon in the top bar: {e:#}"),
    }
}

/// Whether the icon can be seen. Without it, a closed window could not be brought back.
struct Shown {
    running: AtomicBool,
    host: Arc<AtomicBool>,
}

// ── the app around the window ──

pub struct Shell {
    view: Option<Entity<AppView>>,
    window: Option<WindowHandle<AppView>>,
    /// Set while a hidden start gets ready, when no window is open yet.
    starting: bool,
    icon: Arc<Shown>,
    tops: std::sync::mpsc::Sender<Vec<String>>,
    last_top: Vec<String>,
}
impl Global for Shell {}

pub fn start(store: Store, instance: Instance, hidden: bool, ask: Ask, cx: &mut App) {
    let (asks, mut asked) = mpsc::unbounded();
    let (tops, new_tops) = std::sync::mpsc::channel();
    let icon = Arc::new(Shown {
        running: AtomicBool::new(false),
        host: Arc::new(AtomicBool::new(true)),
    });
    let Instance { _lock, listener } = instance;
    if let Some(listener) = listener {
        let asks = asks.clone();
        std::thread::spawn(move || listen(listener, asks));
    }
    let shown = icon.clone();
    std::thread::spawn(move || run_icon(asks, new_tops, shown));

    let hidden = hidden && store.keeps_running();
    cx.set_global(Shell {
        view: None,
        window: None,
        starting: hidden,
        icon,
        tops,
        last_top: vec![],
    });
    cx.on_window_closed(|cx, _| {
        let shell = cx.global::<Shell>();
        let keep = shell.starting || shell.view.as_ref().is_some_and(|v| v.read(cx).keep_running);
        if cx.windows().is_empty() && !(keep && (cx.global::<Shell>().starting || icon_shown(cx))) {
            cx.quit();
        }
    })
    .detach();

    if hidden {
        start_hidden(store, cx);
    } else {
        open(Some(store), ask, cx);
    }
    cx.spawn(async move |cx| {
        // Holds the data folder for as long as the app runs.
        let _lock = _lock;
        while let Ok(ask) = asked.recv().await {
            cx.update(|cx| match ask {
                Ask::Quit => cx.quit(),
                Ask::Reload => {
                    if let Some(view) = cx.global::<Shell>().view.clone() {
                        view.update(cx, |view, cx| view.show_added(cx));
                    }
                }
                ask => open(None, ask, cx),
            });
        }
    })
    .detach();
}

/// Whether the top bar shows the icon right now.
pub fn icon_shown(cx: &App) -> bool {
    cx.try_global::<Shell>().is_some_and(|s| {
        s.icon.running.load(Ordering::Relaxed) && s.icon.host.load(Ordering::Relaxed)
    })
}

/// Shows these titles in the icon's menu.
pub fn show_top(titles: Vec<String>, cx: &mut App) {
    if cx.has_global::<Shell>() {
        let shell = cx.global_mut::<Shell>();
        if shell.last_top != titles {
            shell.last_top = titles.clone();
            let _ = shell.tops.send(titles);
        }
    }
}

/// Brings the window up, making a new one if it was closed.
fn open(store: Option<Store>, ask: Ask, cx: &mut App) {
    let act = move |view: &mut AppView, window: &mut Window, cx: &mut Context<AppView>| {
        if ask == Ask::AddTask {
            view.start_task(window, cx);
        }
    };
    if let Some(window) = cx.global::<Shell>().window {
        let shown = window.update(cx, |view, window, cx| {
            window.activate_window();
            act(view, window, cx);
        });
        if shown.is_ok() {
            return;
        }
    }
    let view = cx.global::<Shell>().view.clone();
    let bounds = Bounds::centered(None, size(px(1204.), px(844.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(924.), px(624.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Affogato".into()),
            ..Default::default()
        }),
        // The app draws its own frame where the system allows it.
        window_decorations: Some(WindowDecorations::Client),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let view = match (view, store) {
            (Some(view), _) => {
                view.update(cx, |view, cx| view.attach(window, cx));
                view
            }
            (None, Some(store)) => cx.new(|cx| AppView::new(store, window, cx)),
            (None, None) => unreachable!("the first window brings the store"),
        };
        view.update(cx, |view, cx| act(view, window, cx));
        cx.global_mut::<Shell>().view = Some(view.clone());
        view
    });
    cx.spawn(async move |cx| match opened.await {
        Ok(window) => cx.update(|cx| {
            cx.global_mut::<Shell>().window = Some(window);
            window
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        }),
        Err(e) => {
            log::error!("Couldn't open the window: {e:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

struct Blank;
impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Starts without showing anything. Controls need a window to be made in, so a tiny one
/// off the screen stands in for a moment.
fn start_hidden(store: Store, cx: &mut App) {
    let corner = Bounds::new(point(px(-10.), px(-10.)), size(px(1.), px(1.)));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(corner)),
        kind: WindowKind::PopUp,
        focus: false,
        titlebar: None,
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| AppView::new(store, window, cx));
        cx.global_mut::<Shell>().view = Some(view);
        cx.new(|_| Blank)
    });
    cx.spawn(async move |cx| {
        let Ok(window) = opened.await else {
            log::error!("Couldn't start in the background.");
            cx.update(|cx| cx.quit());
            return;
        };
        cx.update(|cx| {
            window
                .update(cx, |_, window, _| window.remove_window())
                .ok()
        });
        // With no icon by now, the window is the only way in.
        cx.background_executor()
            .timer(Duration::from_secs(20))
            .await;
        cx.update(|cx| {
            cx.global_mut::<Shell>().starting = false;
            if cx.windows().is_empty() && !icon_shown(cx) {
                open(None, Ask::Open, cx);
            }
        });
    })
    .detach();
}

// ── starting at login ──

fn autostart_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(config.join("autostart").join(format!("{APP_ID}.desktop")))
}

pub fn starts_at_login() -> bool {
    autostart_file().is_some_and(|f| f.exists())
}

pub fn set_start_at_login(on: bool) -> Result<()> {
    let file = autostart_file().context("Couldn't find your settings folder.")?;
    if !on {
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    let app = std::env::current_exe()?;
    let app = app.to_str().context("The app's path has odd characters.")?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(&file, autostart_entry(app))?;
    Ok(())
}

fn autostart_entry(app: &str) -> String {
    // Quoted as the desktop entry specification asks, first for Exec and then for the file.
    let mut quoted = String::new();
    for c in app.chars() {
        match c {
            '"' | '`' | '$' => quoted.extend(["\\\\", &c.to_string()]),
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Affogato\nExec=\"{quoted}\" --hidden\nX-GNOME-Autostart-enabled=true\n"
    )
}

#[cfg(test)]
mod tests {
    // Not everything: gpui has a `test` of its own.
    use super::{Ask, Duration, autostart_entry, claim, fs, icon, listen, mpsc};

    #[test]
    fn a_second_copy_hands_over_and_a_stale_socket_is_replaced() {
        let root = std::env::temp_dir().join(format!("affogato-shell-{}", std::process::id()));
        let first = claim(&root, None).unwrap().unwrap();
        let (asks, mut asked) = mpsc::unbounded();
        let listener = first.listener.unwrap();
        std::thread::spawn(move || listen(listener, asks));
        assert!(claim(&root, Some(Ask::AddTask)).unwrap().is_none());
        let got = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(10));
            asked.try_recv().ok()
        });
        assert_eq!(got, Some(Ask::AddTask));
        drop(first._lock);
        assert!(root.join("affogato.sock").exists());
        assert!(claim(&root, None).unwrap().is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn autostart_paths_are_quoted() {
        let entry = autostart_entry("/home/me/my apps/100%/aff$");
        assert!(entry.contains("Exec=\"/home/me/my apps/100%%/aff\\\\$\" --hidden\n"));
    }

    #[test]
    fn the_icon_loads() {
        let icon = icon().unwrap();
        assert_eq!(icon.data.len() as i32, icon.width * icon.height * 4);
    }
}
