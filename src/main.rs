mod app_ui;
mod library;
mod runtimes;
mod server;
mod settings;
mod sfx;
mod state;
mod steam;
mod stream;
mod text_input;

use gpui::*;
use std::borrow::Cow;
use std::path::Path;

use crate::app_ui::RootView;
use crate::text_input::*;

/// Asset loader: path absolut dibaca apa adanya, path relatif
/// (icons/*.svg, artwork) dicari dari direktori project.
struct FsAssets;

impl gpui::AssetSource for FsAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let direct = Path::new(path);
        let candidates = [
            direct.to_path_buf(),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(path),
            Path::new(env!("CARGO_MANIFEST_DIR")).join(path),
        ];
        for c in candidates {
            if c.exists() {
                if let Ok(bytes) = std::fs::read(&c) {
                    return Ok(Some(Cow::Owned(bytes)));
                }
            }
        }
        Ok(None)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(path);
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                out.push(e.path().to_string_lossy().into_owned().into());
            }
        }
        Ok(out)
    }
}

fn main() {
    let games = library::load_games();
    let shared = state::new_shared(games);
    let cmd_tx = server::spawn_engine(shared.clone());
    if std::env::var("MIRROR_AUTOSTART").map(|v| v == "1").unwrap_or(false) {
        let _ = cmd_tx.send(server::EngineCmd::StartServer);
    }

    Application::new().with_assets(FsAssets).run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, Some("TextInput")),
            KeyBinding::new("delete", Delete, Some("TextInput")),
            KeyBinding::new("left", Left, Some("TextInput")),
            KeyBinding::new("right", Right, Some("TextInput")),
            KeyBinding::new("shift-left", SelectLeft, Some("TextInput")),
            KeyBinding::new("shift-right", SelectRight, Some("TextInput")),
            KeyBinding::new("home", Home, Some("TextInput")),
            KeyBinding::new("end", End, Some("TextInput")),
            KeyBinding::new("cmd-a", SelectAll, Some("TextInput")),
            KeyBinding::new("ctrl-a", SelectAll, Some("TextInput")),
            KeyBinding::new("cmd-v", Paste, Some("TextInput")),
            KeyBinding::new("ctrl-v", Paste, Some("TextInput")),
            KeyBinding::new("cmd-c", Copy, Some("TextInput")),
            KeyBinding::new("ctrl-c", Copy, Some("TextInput")),
            KeyBinding::new("cmd-x", Cut, Some("TextInput")),
            KeyBinding::new("ctrl-x", Cut, Some("TextInput")),
        ]);

        let bounds = Bounds::centered(None, size(px(1920.), px(1080.)), cx);
        let shared2 = shared.clone();
        let cmd_tx2 = cmd_tx.clone();
        let windowed = std::env::var("MIRROR_WINDOWED").map(|v| v == "1").unwrap_or(false);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(if windowed {
                    WindowBounds::Windowed(bounds)
                } else {
                    WindowBounds::Fullscreen(bounds)
                }),
                titlebar: None,
                window_min_size: Some(size(px(960.), px(540.))),
                app_id: Some("linux-play".to_string()),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| RootView::new(shared2.clone(), cmd_tx2.clone(), cx));
                window.focus(&view.read(cx).root_focus.clone());
                view
            },
        )
        .expect("gagal membuka window host");
    });
}
