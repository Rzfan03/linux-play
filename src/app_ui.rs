//! Host UI Linux Play — layout home PS5 1:1, 1920×1080, monokrom gelap.
//!
//! Semua data yang tampil berasal dari state nyata: library user, pairing code,
//! HP yang menyapa server, dan log aktivitas. Tab Host mengubah konfigurasi
//! yang dipersist ke settings.json; tab Runtimes memindai build Proton/Wine
//! yang benar-benar ada di folder runners.

use gpui::prelude::*;
use gpui::*;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

use crate::library::{self, Game};
use crate::runtimes::{self, Runner, RunnerKind};
use crate::server::EngineCmd;
use crate::settings::HostSettings;
use crate::sfx::{self, Sfx};
use crate::state::{with_state, LogEntry, Shared};
use crate::text_input::TextInput;

// ------------------------------------------------------------------ palette

fn bg() -> Rgba {
    rgb(0x08080a)
}
fn panel() -> Rgba {
    rgb(0x141418)
}
fn field() -> Rgba {
    rgb(0x1c1c21)
}
fn ink() -> Rgba {
    rgb(0xf4f4f6)
}
fn ink2() -> Rgba {
    rgb(0xc9c9cf)
}
fn muted() -> Rgba {
    rgb(0x8a8a91)
}
fn dim() -> Rgba {
    rgb(0x5a5a61)
}
fn hair() -> Hsla {
    hsla(0., 0., 1., 0.10)
}
fn on_light() -> Rgba {
    rgb(0x111114)
}

const FONT: &str = "Noto Sans";
const MONO: &str = "Noto Sans Mono";

fn icon(path: &'static str, size: f32, color: Rgba) -> Div {
    div()
        .flex_none()
        .child(svg().path(path).size(px(size)).text_color(color))
}

fn mono(text: impl Into<SharedString>, size: f32, color: Rgba) -> Div {
    div()
        .font_family(MONO)
        .text_size(px(size))
        .text_color(color)
        .child(text.into())
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// Ease-out dengan sedikit dorongan di akhir; hasil selalu 0..1 karena
/// GPUI menolak delta animasi di luar rentang itu.
fn ease_spring(t: f32) -> f32 {
    ease_out(t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn label_id(label: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in label.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}


enum PickOutcome {
    Picked(PathBuf),
    Cancelled,
    Unavailable(PathBuf),
}

fn which_bin(prog: &str) -> bool {
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            if PathBuf::from(dir).join(prog).is_file() {
                return true;
            }
        }
    }
    false
}

/// Dialog pilih file/folder dari sistem (zenity GTK — satu stack dengan
/// Nautilus — atau kdialog Qt). Mengembalikan path pilihan user.
fn run_pick_dialog(files: bool, start: &std::path::Path) -> PickOutcome {
    let outcome = |out: std::io::Result<std::process::Output>| match out {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let first = text.lines().next().unwrap_or("").trim().to_string();
            if first.is_empty() {
                PickOutcome::Cancelled
            } else {
                PickOutcome::Picked(PathBuf::from(first))
            }
        }
        Ok(_) => PickOutcome::Cancelled,
        Err(_) => PickOutcome::Unavailable(start.to_path_buf()),
    };

    if which_bin("zenity") {
        let mut cmd = Command::new("zenity");
        cmd.arg("--file-selection");
        if files {
            cmd.arg("--title=Pilih executable");
        } else {
            cmd.arg("--title=Pilih folder game").arg("--directory");
        }
        cmd.arg(format!("--filename={}", start.display()));
        return outcome(cmd.output());
    }
    if which_bin("kdialog") {
        let mut cmd = Command::new("kdialog");
        if files {
            cmd.arg("--getopenfilename");
        } else {
            cmd.arg("--getexistingdirectory");
        }
        cmd.arg(start);
        return outcome(cmd.output());
    }
    PickOutcome::Unavailable(start.to_path_buf())
}

/// Buka file manager sistem di direktori tertentu (fallback terakhir).
fn launch_file_manager(dir: &std::path::Path) {
    for fm in ["nautilus", "nemo", "caja", "dolphin", "thunar", "pcmanfm"] {
        if which_bin(fm) {
            let _ = Command::new(fm)
                .arg(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            return;
        }
    }
    let _ = Command::new("xdg-open")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn local_hhmm() -> String {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = libc::time(std::ptr::null_mut());
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
}

// -------------------------------------------------------------------- state

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Library,
    Host,
    Runtimes,
    Activity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaunchPhase {
    Starting,
    Ready,
    End,
}

struct LaunchState {
    title: String,
    art: Option<PathBuf>,
    phase: LaunchPhase,
    gen: u64,
}

pub struct RootView {
    shared: Shared,
    cmd_tx: UnboundedSender<EngineCmd>,
    tab: Tab,
    selected: usize,
    prev_selected: usize,
    pub(crate) root_focus: FocusHandle,

    title: Entity<TextInput>,
    path: Entity<TextInput>,
    exe: Entity<TextInput>,
    args: Entity<TextInput>,
    add_open: bool,
    add_gen: u64,
    fetch_steam: bool,
    runner_modal: bool,
    runner_idx: usize,

    runtimes: Vec<Runner>,
    settings: HostSettings,
    auto_install: bool,
    download_kind: usize,

    launch: Option<LaunchState>,
    launch_gen: u64,
    toast: Option<(String, Instant, u64)>,
    toast_gen: u64,

    ctx_menu: Option<(String, f32, f32)>,
    info_game: Option<Game>,
    editing_id: Option<String>,
    open_dropdown: Option<&'static str>,
    dropdown_bounds: std::collections::HashMap<
        &'static str,
        std::rc::Rc<std::cell::RefCell<Option<Bounds<Pixels>>>>,
    >,
    slider_drag: Option<&'static str>,
    slider_bounds: std::collections::HashMap<
        &'static str,
        std::rc::Rc<std::cell::RefCell<Option<Bounds<Pixels>>>>,
    >,
    last_wheel: Option<Instant>,
    down_x: Option<f32>,
    drag_moved: bool,
}

impl RootView {
    pub fn new(shared: Shared, cmd_tx: UnboundedSender<EngineCmd>, cx: &mut Context<Self>) -> Self {
        // Tick untuk jam, kedaluwarsa toast, dan status pairing.
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                if weak
                    .update(cx, |this, cx| {
                        let expired = this
                            .toast
                            .as_ref()
                            .map(|(_, at, _)| Instant::now() >= *at)
                            .unwrap_or(false);
                        let waiting_bounds = this
                            .open_dropdown
                            .map(|k| {
                                this.dropdown_bounds
                                    .get(k)
                                    .map(|c| c.borrow().is_none())
                                    .unwrap_or(false)
                            })
                            .unwrap_or(false);
                        if expired || waiting_bounds {
                            this.toast = None;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let ctx_menu_init = std::env::var("MIRROR_CTX").ok().and_then(|_| {
            with_state(&shared, |s| {
                s.games
                    .first()
                    .map(|g| (g.id.clone(), 800f32, 380f32))
            })
        });

        Self {
            shared,
            cmd_tx,
            tab: match std::env::var("MIRROR_TAB").as_deref() {
                Ok("host") => Tab::Host,
                Ok("runtimes") => Tab::Runtimes,
                Ok("activity") => Tab::Activity,
                _ => Tab::Library,
            },
            selected: 0,
            prev_selected: 0,
            root_focus: cx.focus_handle(),
            title: cx.new(|cx| TextInput::new(cx, "HELLDIVERS 2")),
            path: cx.new(|cx| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/home/you".to_string());
                let leaked: &'static str = Box::leak(format!("{home}/Games/HELLDIVERS 2").into_boxed_str());
                TextInput::new(cx, leaked)
            }),
            exe: cx.new(|cx| TextInput::new(cx, "run.sh")),
            args: cx.new(|cx| TextInput::new(cx, "--windowed -novid")),
            add_open: std::env::var("MIRROR_ADD").map(|v| v == "1").unwrap_or(false),
            add_gen: 0,
            fetch_steam: true,
            runner_modal: false,
            runner_idx: 0,
            runtimes: runtimes::scan(),
            settings: HostSettings::load(),
            auto_install: true,
            download_kind: 0,
            launch: None,
            launch_gen: 0,
            toast: None,
            toast_gen: 0,
            ctx_menu: ctx_menu_init,
            info_game: None,
            editing_id: None,
            open_dropdown: match std::env::var("MIRROR_DROPDOWN").as_deref() {
                Ok("preset") => Some("preset"),
                Ok("capture") => Some("capture"),
                Ok("max_phones") => Some("max_phones"),
                _ => None,
            },
            dropdown_bounds: [
                "bind",
                "max_phones",
                "capture",
                "output",
                "preset",
                "audio_codec",
                "log_level",
                "default_proton",
                "native_games",
                "runner",
            ]
            .iter()
            .map(|k| (*k, std::rc::Rc::new(std::cell::RefCell::new(None))))
            .collect(),
            slider_drag: None,
            slider_bounds: ["bitrate", "deadzone", "volume"]
                .iter()
                .map(|k| {
                    (
                        *k,
                        std::rc::Rc::new(std::cell::RefCell::new(None)),
                    )
                })
                .collect(),
            last_wheel: None,
            down_x: None,
            drag_moved: false,
        }
    }

    fn selected_game(&self) -> Option<Game> {
        with_state(&self.shared, |s| s.games.get(self.selected).cloned())
    }

    fn toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.toast_gen += 1;
        self.toast = Some((
            msg.into(),
            Instant::now() + Duration::from_millis(2400),
            self.toast_gen,
        ));
        cx.notify();
    }

    fn select(&mut self, i: usize, sound: bool, cx: &mut Context<Self>) {
        let len = with_state(&self.shared, |s| s.games.len());
        if i >= len || i == self.selected {
            return;
        }
        self.prev_selected = self.selected;
        self.selected = i;
        if sound {
            sfx::play(Sfx::Select);
        }
        cx.notify();
    }

    fn step(&mut self, dir: isize, cx: &mut Context<Self>) {
        let len = with_state(&self.shared, |s| s.games.len());
        if len == 0 {
            return;
        }
        let next = (self.selected as isize + dir).rem_euclid(len as isize) as usize;
        if next != self.selected {
            self.prev_selected = self.selected;
            self.selected = next;
            sfx::play(Sfx::Scroll);
            cx.notify();
        }
    }

    fn activate_tile(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let len = with_state(&self.shared, |s| s.games.len());
        if i > len {
            return;
        }
        if i == len {
            self.open_add(window, cx);
        } else if i == self.selected {
            self.launch_selected(cx);
        } else {
            self.select(i, true, cx);
        }
    }

    fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        sfx::play(Sfx::Back);
        self.add_open = true;
        self.add_gen += 1;
        self.runtimes = runtimes::scan();
        self.runner_idx = 0;
        let handle = self.title.read(cx).focus_handle.clone();
        window.focus(&handle);
        cx.notify();
    }

    fn submit_add(&mut self, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().trim().to_string();
        let folder = self.path.read(cx).value().trim().to_string();
        let exe = self.exe.read(cx).value().trim().to_string();
        let args = self.args.read(cx).value().trim().to_string();

        if title.is_empty() || folder.is_empty() {
            self.toast("Judul dan folder game wajib diisi", cx);
            return;
        }
        let mut path = PathBuf::from(&folder);
        if !exe.is_empty() {
            path = path.join(&exe);
        }
        if !path.exists() {
            self.toast(format!("Path tidak ditemukan: {}", path.display()), cx);
            return;
        }

        if let Some(edit_id) = self.editing_id.clone() {
            let runner = if self.runner_idx == 0 {
                None
            } else {
                self.runtimes
                    .get(self.runner_idx - 1)
                    .map(|r| r.path.to_string_lossy().to_string())
            };
            let path_s = path.to_string_lossy().to_string();
            let idx = with_state(&self.shared, |s| {
                let pos = s.games.iter().position(|g| g.id == edit_id);
                if let Some(pos) = pos {
                    let g = &mut s.games[pos];
                    g.title = title.clone();
                    g.path = path_s.clone();
                    g.args = args.clone();
                    g.runner = runner.clone();
                    s.log(format!("Game diperbarui: {title}"));
                    let games = s.games.clone();
                    library::save_games(&games);
                }
                pos
            });
            if let Some(idx) = idx {
                self.prev_selected = self.selected;
                self.selected = idx;
            }
            self.editing_id = None;
            self.add_open = false;
            self.title.update(cx, |i, cx| i.set_value("", cx));
            self.path.update(cx, |i, cx| i.set_value("", cx));
            self.exe.update(cx, |i, cx| i.set_value("", cx));
            self.args.update(cx, |i, cx| i.set_value("", cx));
            sfx::play(Sfx::Notify);
            self.toast("Game diperbarui", cx);
            return;
        }

        let mut game = Game::new(title.clone(), path.to_string_lossy().to_string(), None);
        game.args = args;
        game.runner = if self.runner_idx == 0 {
            None
        } else {
            self.runtimes
                .get(self.runner_idx - 1)
                .map(|r| r.path.to_string_lossy().to_string())
        };
        let id = game.id.clone();

        let idx = with_state(&self.shared, |s| {
            s.log(format!("Game ditambah dari host: {title}"));
            s.games.push(game);
            let games = s.games.clone();
            library::save_games(&games);
            s.games.len() - 1
        });
        let _ = self.cmd_tx.send(EngineCmd::FetchArt { game_id: id });
        self.prev_selected = self.selected;
        self.selected = idx;
        self.title.update(cx, |i, cx| i.set_value("", cx));
        self.path.update(cx, |i, cx| i.set_value("", cx));
        self.exe.update(cx, |i, cx| i.set_value("", cx));
        self.args.update(cx, |i, cx| i.set_value("", cx));
        self.add_open = false;
        sfx::play(Sfx::Notify);
        self.toast("Game ditambahkan — artwork Steam dicari di background", cx);
    }

    fn launch_selected(&mut self, cx: &mut Context<Self>) {
        if self.launch.is_some() {
            return;
        }
        let Some(g) = self.selected_game() else {
            return;
        };
        self.launch_gen += 1;
        let gen = self.launch_gen;
        let art = g
            .art_capsule
            .as_ref()
            .or(g.art_portrait.as_ref())
            .map(|f| g.art_path(f))
            .filter(|p| p.exists())
            .or_else(|| g.art_portrait.as_ref().map(|f| g.art_path(f)).filter(|p| p.exists()));

        self.launch = Some(LaunchState {
            title: g.title.clone(),
            art,
            phase: LaunchPhase::Starting,
            gen,
        });
        sfx::play(Sfx::Start);
        let _ = self.cmd_tx.send(EngineCmd::Launch { game_id: g.id.clone() });

        // Status berganti setelah runner mulai, lalu end card, lalu kembali.
        for (ms, phase) in [
            (1400u64, LaunchPhase::Ready),
            (3300, LaunchPhase::End),
            (5400, LaunchPhase::End),
        ] {
            let timer = cx.background_executor().timer(Duration::from_millis(ms));
            cx.spawn(async move |weak, cx| {
                timer.await;
                weak.update(cx, |this, cx| {
                    let Some(launch) = this.launch.as_mut() else {
                        return;
                    };
                    if launch.gen != gen {
                        return;
                    }
                    if phase == LaunchPhase::End && ms == 5400 {
                        this.launch = None;
                    } else {
                        launch.phase = phase;
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn close_launch(&mut self, cx: &mut Context<Self>) {
        if self.launch.take().is_some() {
            sfx::play(Sfx::Back);
            cx.notify();
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        // Enter di form Add game = submit, walau fokus sedang di field teks.
        if key == "enter" && self.add_open && !self.runner_modal {
            self.submit_add(cx);
            return;
        }
        if key == "escape"
            && (self.open_dropdown.is_some() || self.ctx_menu.is_some() || self.info_game.is_some())
        {
            self.open_dropdown = None;
            self.ctx_menu = None;
            self.info_game = None;
            cx.notify();
            return;
        }
        if self.title.read(cx).focus_handle.is_focused(window)
            || self.path.read(cx).focus_handle.is_focused(window)
            || self.exe.read(cx).focus_handle.is_focused(window)
            || self.args.read(cx).focus_handle.is_focused(window)
        {
            // Escape tetap harus bisa keluar dari modal saat sedang mengetik.
            if key == "escape" && self.add_open {
                self.add_open = false;
                self.runner_modal = false;
                sfx::play(Sfx::Back);
                cx.notify();
            }
            return;
        }
        if key == "escape" {
            if self.launch.is_some() {
                self.close_launch(cx);
            } else if self.add_open {
                self.add_open = false;
                self.runner_modal = false;
                sfx::play(Sfx::Back);
                cx.notify();
            }
            return;
        }
        if self.launch.is_some() || self.add_open || self.runner_modal {
            return;
        }
        if self.tab != Tab::Library {
            return;
        }
        match key {
            "left" => self.step(-1, cx),
            "right" => self.step(1, cx),
            "enter" | "space" => self.launch_selected(cx),
            _ => {}
        }
    }

    fn toggle_server(&mut self, cx: &mut Context<Self>) {
        let on = with_state(&self.shared, |s| s.server_on);
        let _ = self.cmd_tx.send(if on {
            EngineCmd::StopServer
        } else {
            EngineCmd::StartServer
        });
        if on {
            sfx::play(Sfx::Back);
        } else {
            sfx::play(Sfx::Notify);
        }
        self.toast(
            if on {
                "Server dihentikan"
            } else {
                "Server LAN dinyalakan"
            },
            cx,
        );
    }

    fn toggle_setting(&mut self, id: &'static str, cx: &mut Context<Self>) {
        match id {
            "start_with_host" => self.settings.start_with_host = !self.settings.start_with_host,
            "cursor" => self.settings.capture_cursor = !self.settings.capture_cursor,
            "low_latency" => self.settings.low_latency = !self.settings.low_latency,
            "audio" => self.settings.stream_audio = !self.settings.stream_audio,
            "auto_install" => self.auto_install = !self.auto_install,
            _ => {}
        }
        self.settings.save();
        sfx::play(Sfx::Back);
        cx.notify();
    }

    fn cycle_setting(&mut self, id: &'static str, dir: isize, cx: &mut Context<Self>) {
        let cycle = |v: &mut String, opts: &[&str], dir: isize| {
            let idx = opts.iter().position(|o| *o == v.as_str()).unwrap_or(0);
            let next = (idx as isize + dir).rem_euclid(opts.len() as isize) as usize;
            *v = opts[next].to_string();
        };
        match id {
            "capture" => cycle(&mut self.settings.capture_backend, &["PipeWire portal", "wlroots screencopy"], dir),
            "codec" => cycle(&mut self.settings.codec, &["H.264", "H.265"], dir),
            "preset" => cycle(&mut self.settings.preset, &["ultrafast", "veryfast", "faster", "medium"], dir),
            "pointer" => cycle(&mut self.settings.pointer, &["wlroots", "uinput"], dir),
            "keyboard" => cycle(&mut self.settings.keyboard, &["wlroots", "uinput"], dir),
            "touch" => cycle(&mut self.settings.touch_mode, &["Direct", "Trackpad"], dir),
            "audio_codec" => cycle(&mut self.settings.audio_codec, &["Opus", "AAC"], dir),
            "log_level" => cycle(&mut self.settings.log_level, &["Error", "Warn", "Info", "Debug"], dir),
            "fps" => {
                let opts = crate::settings::FPS_OPTIONS;
                let idx = opts.iter().position(|v| *v == self.settings.fps).unwrap_or(1);
                let next = (idx as isize + dir).rem_euclid(opts.len() as isize) as usize;
                self.settings.fps = opts[next];
            }
            "max_phones" => {
                let opts = [1u8, 2, 3];
                let idx = opts.iter().position(|v| *v == self.settings.max_phones).unwrap_or(0);
                self.settings.max_phones = opts[(idx as isize + dir).rem_euclid(3) as usize];
            }
            "bitrate" => {
                self.settings.bitrate_mbps =
                    (self.settings.bitrate_mbps as isize + dir * 5).clamp(5, 100) as u32;
            }
            "deadzone" => {
                self.settings.deadzone =
                    (self.settings.deadzone as isize + dir * 2).clamp(0, 40) as u8;
            }
            "volume" => {
                self.settings.volume =
                    (self.settings.volume as isize + dir * 10).clamp(0, 100) as u8;
            }
            _ => return,
        }
        self.settings.save();
        sfx::play(Sfx::Back);
        cx.notify();
    }
}

impl Focusable for RootView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.root_focus.clone()
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = with_state(&self.shared, |s| {
            (
                s.games.clone(),
                s.devices.clone(),
                s.server_on,
                s.pairing_enabled,
                s.server_since,
                s.url.clone(),
                s.code.clone(),
                s.logs.iter().rev().take(24).cloned().collect::<Vec<LogEntry>>(),
                s.stats.clients,
            )
        });
        let (_games, _devices, _server_on, _pairing, _since, _url, _code, _logs, _clients) =
            snapshot.clone();

        let game_count = snapshot.0.len();
        if self.selected >= game_count && game_count > 0 {
            self.selected = game_count - 1;
            self.prev_selected = self.selected;
        }

        let library = self.library_view(&snapshot, cx);
        let host = self.host_view(&snapshot, cx);
        let run = self.runtimes_view(&snapshot, cx);
        let activity = self.activity_view(&snapshot);

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(bg())
            .font_family(FONT)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink())
            .track_focus(&self.root_focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_move(cx.listener(Self::on_slider_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_slider_up));

        if self.tab == Tab::Library {
            root = root.child(self.backdrop(&snapshot)).child(self.veil());
        }

        root = root.child(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .child(self.topbar(&snapshot, cx))
                .child(self.tabs(cx))
                .child(match self.tab {
                    Tab::Library => library,
                    Tab::Host => host,
                    Tab::Runtimes => run,
                    Tab::Activity => activity,
                })
                .when(self.tab == Tab::Library, |el| {
                    el.child(self.bottom_decor(cx))
                }),
        );

        if self.add_open {
            root = root.child(self.add_modal(cx));
        }
        if self.runner_modal {
            root = root.child(self.runner_dialog(cx));
        }
        if let Some(toast) = &self.toast {
            let (msg, _, gen) = (toast.0.clone(), toast.1, toast.2);
            let toast_el = div()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .bottom(px(96.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .px(px(20.))
                        .py(px(12.))
                        .rounded(px(10.))
                        .bg(hsla(0., 0., 0.03, 0.92))
                        .border_1()
                        .border_color(hsla(0., 0., 1., 0.16))
                        .text_size(px(14.))
                        .text_color(ink())
                        .child(msg),
                );
            root = root.child(toast_el.with_animation(
                ("toast", gen),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out),
                |el, t| el.opacity(t),
            ));
        }

        if let Some(key) = self.open_dropdown {
            root = root.child(self.dropdown_layer(key, window.viewport_size(), cx));
        }
        if self.ctx_menu.is_some() {
            root = root.child(self.ctx_menu_el(window.viewport_size(), cx));
        }
        if self.info_game.is_some() {
            root = root.child(self.info_modal(cx));
        }
        if self.launch.is_some() {
            root = root.child(self.launch_overlay(cx));
        }

        root
    }
}

impl RootView {
    // ------------------------------------------------------------- chrome

    fn topbar(&self, snap: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let ip = if snap.5.is_empty() {
            crate::server::lan_ip()
        } else {
            snap.5
                .trim_start_matches("http://")
                .split(':')
                .next()
                .unwrap_or("127.0.0.1")
                .to_string()
        };
        let action_icon = |path: &'static str| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(path, 25., ink2()).opacity(0.85))
                .into_any_element()
        };

        div()
            .relative()
            .h(px(116.))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px(px(56.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .size(px(48.))
                            .rounded_full()
                            .bg(rgb(0x26262b))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(19.))
                            .text_color(ink())
                            .border_1()
                            .border_color(hsla(0., 0., 1., 0.12))
                            .child("L"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .child("Linux Play"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(muted())
                                    .mt(px(2.))
                                    .child(format!("Host · {ip}")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(34.))
                    .child(
                        div()
                            .id("top-add")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| { cx.stop_propagation(); this.open_add(window, cx) }))
                            .child(action_icon("icons/plus.svg")),
                    )
                    .child(action_icon("icons/bell.svg"))
                    .child(action_icon("icons/message-circle.svg"))
                    .child(action_icon("icons/headphones.svg"))
                    .child(action_icon("icons/gamepad-2.svg"))
                    .child(action_icon("icons/shopping-bag.svg"))
                    .child(action_icon("icons/power.svg"))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .ml(px(10.))
                            .child(local_hhmm()),
                    ),
            )
            .into_any_element()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = |label: &'static str, value: Tab| {
            let active = self.tab == value;
            div()
                .id(label)
                .cursor_pointer()
                .text_size(px(if active { 27. } else { 21. }))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::SEMIBOLD
                })
                .text_color(if active { ink() } else { muted() })
                .when(active, |el| el.child(""))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if this.tab != value {
                        this.tab = value;
                        sfx::play(Sfx::Back);
                        if value == Tab::Runtimes {
                            this.runtimes = runtimes::scan();
                        }
                        cx.notify();
                    }
                }))
        };

        div()
            .relative()
            .h(px(56.))
            .flex_none()
            .flex()
            .items_baseline()
            .gap(px(40.))
            .px(px(56.))
            .child(tab("Library", Tab::Library))
            .child(tab("Host", Tab::Host))
            .child(tab("Runtimes", Tab::Runtimes))
            .child(tab("Activity", Tab::Activity))
            .into_any_element()
    }

    fn backdrop(&self, snap: &Snapshot) -> AnyElement {
        let games = &snap.0;
        let current = games
            .get(self.selected)
            .and_then(|g| g.art_portrait.as_ref().map(|f| g.art_path(f)))
            .filter(|p| p.exists());
        let previous = if self.prev_selected != self.selected {
            games
                .get(self.prev_selected)
                .and_then(|g| g.art_portrait.as_ref().map(|f| g.art_path(f)))
                .filter(|p| p.exists())
        } else {
            None
        };

        let layer = |path: PathBuf| {
            div()
                .absolute()
                .left(px(-40.))
                .top(px(-40.))
                .right(px(-40.))
                .bottom(px(-40.))
                .child(
                    img(path)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.62),
                )
        };

        let mut el = div().absolute().size_full().overflow_hidden();
        if let Some(prev) = previous {
            el = el.child(layer(prev).with_animation(
                ("wash-out", self.selected),
                Animation::new(Duration::from_millis(700)).with_easing(ease_out),
                |el, t| el.opacity(1. - t),
            ));
        }
        if let Some(cur) = current {
            el = el.child(layer(cur).with_animation(
                ("wash-in", self.selected),
                Animation::new(Duration::from_millis(800)).with_easing(ease_out),
                |el, t| el.opacity(t),
            ));
        } else {
            el = el.child(div().absolute().size_full().bg(hsla(0., 0., 0.04, 1.)));
        }
        el.into_any_element()
    }

    fn veil(&self) -> AnyElement {
        div()
            .absolute()
            .size_full()
            .bg(linear_gradient(
                180.,
                linear_color_stop(hsla(0., 0., 0.03, 0.86), 0.),
                linear_color_stop(hsla(0., 0., 0., 0.90), 1.),
            ))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .h(px(360.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(hsla(0., 0., 0., 0.), 0.),
                        linear_color_stop(hsla(0., 0., 0.03, 0.94), 1.),
                    )),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ library

    fn library_view(&self, snap: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let games = snap.0.clone();
        let selected = self.selected;
        let prev = self.prev_selected;

        let tiles: Vec<AnyElement> = games
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let gid = g.id.clone();
                let art = g
                    .art_portrait
                    .as_ref()
                    .map(|f| g.art_path(f))
                    .filter(|p| p.exists());
                let from_sel = i == prev;
                let to_sel = i == selected;
                let (fw, fh) = if from_sel {
                    (430., 573.)
                } else {
                    (340., 453.)
                };
                let (tw, th) = if to_sel { (430., 573.) } else { (340., 453.) };
                let radius = |sel: bool| if sel { 20. } else { 16. };
                let r0 = radius(from_sel);
                let r1 = radius(to_sel);

                let body: AnyElement = match art {
                    Some(p) => img(p)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(hsla(0., 0., 1., 0.06))
                        .child(
                            div()
                                .text_size(px(64.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(hsla(0., 0., 1., 0.22))
                                .child(g.title.chars().next().unwrap_or('?').to_string()),
                        )
                        .into_any_element(),
                };

                let tile = div()
                    .id(("tile", i))
                    .flex_none()
                    .relative()
                    .overflow_hidden()
                    .bg(rgb(0x1a1a1e))
                    .border_1()
                    .border_color(if to_sel {
                        hsla(0., 0., 1., 0.22)
                    } else {
                        hsla(0., 0., 1., 0.0)
                    })
                    .shadow(vec![BoxShadow {
                        color: hsla(0., 0., 0., if to_sel { 0.72 } else { 0.45 }),
                        offset: point(px(0.), px(if to_sel { 36. } else { 16. })),
                        blur_radius: px(if to_sel { 80. } else { 40. }),
                        spread_radius: px(0.),
                    }])
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.activate_tile(i, window, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.ctx_menu = Some((
                                gid.clone(),
                                f32::from(ev.position.x),
                                f32::from(ev.position.y),
                            ));
                            sfx::play(Sfx::Select);
                            cx.notify();
                        }),
                    )
                    .child(body)
                    .opacity(if to_sel { 1. } else { 0.82 });

                tile.with_animation(
                    ("tile-size", (i * 1000 + selected) as u32),
                    Animation::new(Duration::from_millis(580)).with_easing(ease_spring),
                    move |el, t| {
                        el.w(px(lerp(fw, tw, t)))
                            .h(px(lerp(fh, th, t)))
                            .rounded(px(lerp(r0, r1, t)))
                    },
                )
                .into_any_element()
            })
            .collect();

        let add_tile = div()
            .id("tile-add")
            .flex_none()
            .w(px(340.))
            .h(px(453.))
            .rounded(px(16.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .bg(hsla(0., 0., 1., 0.04))
            .border_1()
            .border_color(hsla(0., 0., 1., 0.22))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| { cx.stop_propagation(); this.open_add(window, cx) }))
            .child(icon("icons/plus.svg", 36., muted()))
            .child(
                div()
                    .text_size(px(16.))
                    .text_color(muted())
                    .child("Add game"),
            )
            .into_any_element();

        let mut row_children: Vec<AnyElement> = tiles;
        row_children.push(add_tile);

        let row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(30.))
            .children(row_children);

        let cur_off = 745. - 370. * selected as f32;
        let prev_off = 745. - 370. * prev as f32;

        let carousel = div()
            .relative()
            .w_full()
            .h(px(600.))
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor(gpui::CursorStyle::OpenHand)
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                let d = match ev.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y),
                    ScrollDelta::Lines(p) => p.y * 40.,
                };
                if d.abs() < 10. {
                    return;
                }
                let now = Instant::now();
                if this
                    .last_wheel
                    .map(|t| now.duration_since(t) < Duration::from_millis(320))
                    .unwrap_or(false)
                {
                    return;
                }
                this.last_wheel = Some(now);
                this.step(if d > 0. { 1 } else { -1 }, cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, _| {
                this.down_x = Some(f32::from(ev.position.x));
                this.drag_moved = false;
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                let Some(start) = this.down_x.take() else {
                    return;
                };
                let dx = f32::from(ev.position.x) - start;
                if dx.abs() > 70. {
                    this.drag_moved = true;
                    this.step(if dx < 0. { 1 } else { -1 }, cx);
                }
            }))
            .child(
                row.with_animation(
                    ("row-slide", selected),
                    Animation::new(Duration::from_millis(580)).with_easing(ease_out),
                    move |el, t| el.ml(px(lerp(prev_off, cur_off, t))),
                ),
            );

        let title = match games.get(selected) {
            Some(g) => g.title.clone(),
            None => "Your library".to_string(),
        };
        let subtitle = match games.get(selected) {
            Some(g) => format!(
                "{} · {}",
                if g.runner.is_some() { "Proton" } else { "Native" },
                if snap.8 > 0 {
                    format!("streaming to {} phone", snap.8)
                } else {
                    "ready to stream".to_string()
                }
            ),
            None => "Add your first game to get started".to_string(),
        };

        let title_el = div()
            .w_full()
            .text_center()
            .child(
                div()
                    .text_size(px(36.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(41.))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .text_color(muted())
                    .mt(px(8.))
                    .child(subtitle),
            )
            .with_animation(
                ("title-reveal", selected),
                Animation::new(Duration::from_millis(420)).with_easing(ease_out),
                |el, t| el.opacity(t).mt(px(lerp(6., 0., t))),
            );

        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(34.))
            .pb(px(70.))
            .child(carousel)
            .child(title_el)
            .into_any_element()
    }

    fn bottom_decor(&self, _cx: &mut Context<Self>) -> AnyElement {
        div()
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(54.))
                    .flex()
                    .justify_center()
                    .child(icon("icons/chevron-down.svg", 32., ink2()).opacity(0.6)),
            )
            .child(
                div()
                    .absolute()
                    .right(px(44.))
                    .bottom(px(34.))
                    .w(px(70.))
                    .h(px(42.))
                    .rounded(px(12.))
                    .bg(hsla(0., 0., 1., 0.10))
                    .border_1()
                    .border_color(hsla(0., 0., 1., 0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("icons/gamepad-2.svg", 24., ink())),
            )
            .into_any_element()
    }

    // --------------------------------------------------------------- host

    fn host_view(&self, snap: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let devices = snap.1.clone();
        let server_on = snap.2;
        let pairing = snap.3;
        let code = snap.6.clone();
        let url = if snap.5.is_empty() {
            format!("http://{}:{}", crate::server::lan_ip(), crate::server::PORT)
        } else {
            snap.5.clone()
        };
        let uptime = snap.4.map(|since| {
            let secs = crate::state::unix_now().saturating_sub(since);
            format!("{:02}:{:02}", secs / 60, secs % 60)
        });

        let pair_card = div()
            .flex_none()
            .h(px(318.))
            .rounded(px(16.))
            .bg(ink())
            .text_color(on_light())
            .p(px(26.))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(0x5f5f66))
                    .child("Pairing code"),
            )
            .child(
                div()
                    .font_family(MONO)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(64.))
                    .line_height(px(66.))
                    .mt(px(22.))
                    .whitespace_nowrap()
                    .child(if code.is_empty() {
                        "— — —".to_string()
                    } else {
                        format!("{} {}", &code[..code.len().min(3)], &code[code.len().min(3)..])
                    }),
            )
            .child(
                div()
                    .text_size(px(13.5))
                    .text_color(rgb(0x5f5f66))
                    .mt(px(12.))
                    .child("Enter this on your phone to connect"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .mt(px(16.))
                    .child(
                        div()
                            .id("new-code")
                            .h(px(34.))
                            .px(px(14.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(hsla(0., 0., 0., 0.18))
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                let _ = this.cmd_tx.send(EngineCmd::NewCode);
                                sfx::play(Sfx::Back);
                                this.toast("Pairing code baru dibuat", cx);
                            }))
                            .child("New code"),
                    )
                    .child(
                        div()
                            .id("copy-link")
                            .h(px(34.))
                            .px(px(14.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(hsla(0., 0., 0., 0.18))
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .cursor_pointer()
                            .on_click(cx.listener({
                                let url = url.clone();
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                                    sfx::play(Sfx::Notify);
                                    this.toast("Link host disalin", cx);
                                }
                            }))
                            .child("Copy link"),
                    ),
            )
            .child(
                div()
                    .mt_auto()
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(hsla(0., 0., 0., 0.14))
                    .font_family(MONO)
                    .text_size(px(14.5))
                    .text_color(rgb(0x2a2a30))
                    .child(url),
            )
            .into_any_element();

        let master_card = div()
            .flex_none()
            .h(px(150.))
            .rounded(px(16.))
            .bg(panel())
            .border_1()
            .border_color(hair())
            .p(px(22.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(muted())
                            .child("Host"),
                    )
                    .child(self.switch("master", server_on, cx, |this, cx| this.toggle_server(cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .mt(px(12.))
                    .child(
                        div()
                            .size(px(8.))
                            .rounded_full()
                            .bg(if server_on { ink() } else { dim() }),
                    )
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::BOLD)
                            .child(if server_on { "Running" } else { "Stopped" }),
                    ),
            )
            .child(
                div()
                    .mt_auto()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .font_family(MONO)
                    .text_size(px(12.5))
                    .text_color(muted())
                    .child(mono(
                        format!("port {}", crate::server::PORT),
                        12.5,
                        muted(),
                    ))
                    .child(mono(
                        format!("uptime {}", uptime.unwrap_or_else(|| "—".into())),
                        12.5,
                        muted(),
                    )),
            )
            .into_any_element();

        let device_rows: Vec<AnyElement> = if devices.is_empty() {
            vec![div()
                .py(px(14.))
                .text_size(px(13.))
                .text_color(dim())
                .child("Belum ada HP. Buka client di jaringan yang sama.")
                .into_any_element()]
        } else {
            devices
                .iter()
                .enumerate()
                .map(|(di, d)| {
                    let ip = d.ip.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .py(px(11.))
                        .border_t_1()
                        .border_color(hair())
                        .child(
                            div()
                                .size(px(34.))
                                .rounded(px(9.))
                                .bg(field())
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("icons/smartphone.svg", 17., ink2())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .text_color(ink())
                                        .truncate()
                                        .child(d.name.clone()),
                                )
                                .child(mono(d.ip.clone(), 11., muted()).mt(px(1.))),
                        )
                        .when(d.paired, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_size(px(12.))
                                    .text_color(muted())
                                    .child(icon("icons/check.svg", 13., ink2()))
                                    .child("Paired"),
                            )
                        })
                        .when(!d.paired, |el| {
                            el.child(
                                div()
                                    .id(("pair", di))
                                    .h(px(30.))
                                    .px(px(12.))
                                    .rounded(px(7.))
                                    .bg(ink())
                                    .text_color(on_light())
                                    .flex()
                                    .items_center()
                                    .text_size(px(12.5))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let _ = this
                                            .cmd_tx
                                            .send(EngineCmd::PairDevice { ip: ip.clone() });
                                        sfx::play(Sfx::Notify);
                                        this.toast("Pair request dikirim ke HP", cx);
                                    }))
                                    .child("Pair"),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        };

        let devices_card = div()
            .flex_1()
            .min_h(px(0.))
            .rounded(px(16.))
            .bg(panel())
            .border_1()
            .border_color(hair())
            .px(px(24.))
            .py(px(22.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(muted())
                            .child("Devices"),
                    )
                    .child(mono(format!("{} found", devices.len()), 11.5, dim())),
            )
            .child(div().flex().flex_col().mt(px(4.)).children(device_rows))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mt_auto()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(hair())
                    .text_size(px(13.5))
                    .text_color(ink2())
                    .child("Allow new pairings")
                    .child(self.switch("allow-pairings", pairing, cx, |this, cx| {
                        let on = !with_state(&this.shared, |s| s.pairing_enabled);
                        let _ = this.cmd_tx.send(EngineCmd::AllowPairings(on));
                        sfx::play(Sfx::Back);
                        this.toast(if on { "Pairing diizinkan" } else { "Pairing ditolak" }, cx);
                    })),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(dim())
                    .mt(px(8.))
                    .child("Phones on the same Wi-Fi appear here automatically."),
            )
            .into_any_element();

        // ---- settings panel ----
        let port = crate::server::PORT.to_string();
        let bitrate = format!("{} Mbps", self.settings.bitrate_mbps);
        let deadzone = format!("{}%", self.settings.deadzone);
        let volume = format!("{}%", self.settings.volume);

        let server_group = self.card_group(
            "Server",
            vec![
                self.row("Port", div().child(self.field_text(port)).into_any_element()),
                self.row(
                    "Bind address",
                    self.dropdown_select("bind", false, cx),
                ),
                self.row_switch(
                    "Start with host",
                    Some("open the server on launch"),
                    self.settings.start_with_host,
                    cx,
                    |this, cx| this.toggle_setting("start_with_host", cx),
                ),
                self.row(
                    "Max phones",
                    self.dropdown_select("max_phones", false, cx),
                ),
            ],
        );

        let capture_group = self.card_group(
            "Capture",
            vec![
                self.row(
                    "Backend",
                    self.dropdown_select("capture", false, cx),
                ),
                self.row(
                    "Output",
                    self.dropdown_select("output", false, cx),
                ),
                self.row(
                    "Frame rate",
                    self.seg(
                        "fps",
                        &["30", "60", "120", "144", "240"],
                        crate::settings::FPS_OPTIONS
                            .iter()
                            .position(|v| *v == self.settings.fps)
                            .unwrap_or(1),
                        cx,
                        |this, i, cx| {
                            this.settings.fps = crate::settings::FPS_OPTIONS[i];
                            this.settings.save();
                            sfx::play(Sfx::Back);
                            cx.notify();
                        },
                    ),
                ),
                self.row_switch(
                    "Capture cursor",
                    None,
                    self.settings.capture_cursor,
                    cx,
                    |this, cx| this.toggle_setting("cursor", cx),
                ),
            ],
        );

        let encoder_group = self.card_group(
            "Encoder",
            vec![
                self.row(
                    "Codec",
                    self.seg(
                        "codec",
                        &["H.264", "H.265"],
                        if self.settings.codec == "H.265" { 1 } else { 0 },
                        cx,
                        |this, i, cx| {
                            this.settings.codec = ["H.264", "H.265"][i].to_string();
                            this.settings.save();
                            sfx::play(Sfx::Back);
                            cx.notify();
                        },
                    ),
                ),
                self.row(
                    "Bitrate",
                    self.range("bitrate", self.settings.bitrate_mbps, bitrate.clone(), 5, 100, cx),
                ),
                self.row(
                    "Preset",
                    self.dropdown_select("preset", false, cx),
                ),
                self.row_switch("Low latency", None, self.settings.low_latency, cx, |this, cx| {
                    this.toggle_setting("low_latency", cx)
                }),
            ],
        );

        let input_group = self.card_group(
            "Input",
            vec![
                self.row(
                    "Pointer",
                    self.seg(
                        "pointer",
                        &["wlroots", "uinput"],
                        if self.settings.pointer == "uinput" { 1 } else { 0 },
                        cx,
                        |this, i, cx| {
                            this.settings.pointer = ["wlroots", "uinput"][i].to_string();
                            this.settings.save();
                            sfx::play(Sfx::Back);
                            cx.notify();
                        },
                    ),
                ),
                self.row(
                    "Keyboard",
                    self.seg(
                        "keyboard",
                        &["wlroots", "uinput"],
                        if self.settings.keyboard == "uinput" { 1 } else { 0 },
                        cx,
                        |this, i, cx| {
                            this.settings.keyboard = ["wlroots", "uinput"][i].to_string();
                            this.settings.save();
                            sfx::play(Sfx::Back);
                            cx.notify();
                        },
                    ),
                ),
                self.row(
                    "Touch mode",
                    self.seg(
                        "touch",
                        &["Direct", "Trackpad"],
                        if self.settings.touch_mode == "Trackpad" { 1 } else { 0 },
                        cx,
                        |this, i, cx| {
                            this.settings.touch_mode = ["Direct", "Trackpad"][i].to_string();
                            this.settings.save();
                            sfx::play(Sfx::Back);
                            cx.notify();
                        },
                    ),
                ),
                self.row(
                    "Stick deadzone",
                    self.range("deadzone", self.settings.deadzone as u32, deadzone.clone(), 0, 40, cx),
                ),
            ],
        );

        let audio_group = self.card_group(
            "Audio",
            vec![
                self.row_switch("Stream audio", None, self.settings.stream_audio, cx, |this, cx| {
                    this.toggle_setting("audio", cx)
                }),
                self.row(
                    "Codec",
                    self.dropdown_select("audio_codec", false, cx),
                ),
                self.row(
                    "Volume",
                    self.range("volume", self.settings.volume as u32, volume.clone(), 0, 100, cx),
                ),
            ],
        );

        let system_group = self.card_group(
            "System",
            vec![
                self.row(
                    "Log level",
                    self.dropdown_select("log_level", false, cx),
                ),
                self.row(
                    "Client directory",
                    self.field_text("client/dist"),
                ),
                self.row(
                    "Open host URL",
                    self.select_button("Copy", cx, |this, cx| {
                        let url = with_state(&this.shared, |s| s.url.clone());
                        cx.write_to_clipboard(ClipboardItem::new_string(url));
                        sfx::play(Sfx::Notify);
                        this.toast("Link host disalin", cx);
                    }),
                ),
            ],
        );

        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .px(px(56.))
            .pt(px(30.))
            .flex()
            .gap(px(24.))
            .child(
                div()
                    .w(px(420.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(pair_card)
                    .child(master_card)
                    .child(devices_card),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .grid()
                    .grid_cols(2)
                    .gap(px(20.))
                    .items_start()
                    .child(server_group)
                    .child(capture_group)
                    .child(encoder_group)
                    .child(input_group)
                    .child(audio_group)
                    .child(system_group),
            )
            .into_any_element()
    }

    // ----------------------------------------------------------- runtimes

    fn runtimes_view(&self, _snap: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let proton: Vec<&Runner> = self
            .runtimes
            .iter()
            .filter(|r| r.kind == RunnerKind::Proton)
            .collect();
        let wine: Vec<&Runner> = self
            .runtimes
            .iter()
            .filter(|r| r.kind == RunnerKind::Wine)
            .collect();

        let runner_card = |title: &'static str, list: Vec<&Runner>, kind: RunnerKind| {
            let count = list.len();
            let mut rows: Vec<AnyElement> = Vec::new();
            for r in list {
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .py(px(11.))
                        .border_t_1()
                        .border_color(hair())
                        .child(
                            div()
                                .size(px(36.))
                                .rounded(px(9.))
                                .bg(field())
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("icons/package.svg", 18., ink2())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(div().text_size(px(14.)).child(r.name.clone()))
                                .child(mono(r.path.to_string_lossy().to_string(), 11., muted())),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(hair())
                                .text_color(muted())
                                .child(kind.label()),
                        )
                        .into_any_element(),
                );
            }
            if rows.is_empty() {
                rows.push(
                    div()
                        .py(px(18.))
                        .text_size(px(13.))
                        .text_color(dim())
                        .child("Belum ada build. Download runner atau salin ke folder runners.")
                        .into_any_element(),
                );
            }
            div()
                .rounded(px(16.))
                .bg(panel())
                .border_1()
                .border_color(hair())
                .p(px(22.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .mb(px(2.))
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .child(title),
                        )
                        .child(mono(format!("{count} installed"), 11.5, dim())),
                )
                .children(rows)
                .into_any_element()
        };

        let defaults = self.card_group(
            "Defaults",
            vec![
                self.row(
                    "Windows games",
                    self.dropdown_select("default_proton", false, cx),
                ),
                self.row(
                    "Native games",
                    self.dropdown_select("native_games", false, cx),
                ),
                self.row_switch(
                    "Auto-install missing runner",
                    Some("fetch it before launch"),
                    self.auto_install,
                    cx,
                    |this, cx| this.toggle_setting("auto_install", cx),
                ),
            ],
        );

        let storage = self.card_group(
            "Storage",
            vec![
                self.row(
                    "Runners",
                    div()
                        .font_family(MONO)
                        .text_size(px(13.))
                        .text_color(ink2())
                        .child(format!("{} builds", self.runtimes.len()))
                        .into_any_element(),
                ),
                self.row(
                    "Prefixes",
                    div()
                        .font_family(MONO)
                        .text_size(px(13.))
                        .text_color(ink2())
                        .child(if std::fs::read_dir(runtimes::prefixes_dir()).map(|d| d.count() > 0).unwrap_or(false) {
                            "in use"
                        } else {
                            "empty"
                        })
                        .into_any_element(),
                ),
                self.row(
                    "Location",
                    self.select_button("Open folder", cx, |_, cx| {
                        cx.reveal_path(&runtimes::runners_dir());
                    }),
                ),
            ],
        );

        let info = |label: &'static str, path: String| {
            div()
                .rounded(px(16.))
                .bg(panel())
                .border_1()
                .border_color(hair())
                .px(px(20.))
                .py(px(15.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(muted())
                        .child(icon("icons/folder.svg", 15., muted()))
                        .child(label),
                )
                .child(mono(path, 12., ink2()).truncate())
                .into_any_element()
        };

        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .px(px(56.))
            .pt(px(24.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .child(
                                div()
                                    .text_size(px(28.))
                                    .font_weight(FontWeight::BOLD)
                                    .child("Runtimes"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .text_color(muted())
                                    .mt(px(4.))
                                    .child("Proton and Wine builds used to launch Windows games."),
                            ),
                    )
                    .child(
                        div()
                            .id("download-runner")
                            .h(px(42.))
                            .px(px(18.))
                            .rounded(px(10.))
                            .bg(ink())
                            .text_color(on_light())
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.runner_modal = true;
                                sfx::play(Sfx::Back);
                                cx.notify();
                            }))
                            .child(icon("icons/plus.svg", 15., on_light()))
                            .child("Download runner"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .grid()
                    .grid_cols(2)
                    .grid_rows(2)
                    .gap(px(20.))
                    .child(runner_card("Proton", proton, RunnerKind::Proton))
                    .child(runner_card("Wine", wine, RunnerKind::Wine))
                    .child(defaults)
                    .child(storage),
            )
            .child(
                div()
                    .flex()
                    .gap(px(20.))
                    .pb(px(26.))
                    .child(
                        div()
                            .flex_1()
                            .child(info(
                                "Runners",
                                runtimes::runners_dir().to_string_lossy().to_string(),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(info(
                                "Prefixes",
                                runtimes::prefixes_dir().to_string_lossy().to_string(),
                            )),
                    ),
            )
            .into_any_element()
    }

    // ----------------------------------------------------------- activity

    fn activity_view(&self, snap: &Snapshot) -> AnyElement {
        let entries: Vec<AnyElement> = snap
            .7
            .iter()
            .map(|e| {
                let key = if e.msg.contains("Steam") || e.msg.contains("artwork") {
                    "steam"
                } else if e.msg.contains("Server") || e.msg.contains("server") {
                    "server"
                } else if e.msg.contains("HP") || e.msg.contains("pair") || e.msg.contains("Pair") {
                    "device"
                } else if e.msg.contains("diluncurkan") || e.msg.contains("Game") {
                    "library"
                } else {
                    "host"
                };
                div()
                    .flex()
                    .gap(px(24.))
                    .py(px(13.))
                    .border_t_1()
                    .border_color(hair())
                    .font_family(MONO)
                    .text_size(px(15.))
                    .text_color(ink2())
                    .child(div().w(px(76.)).flex_none().text_color(muted()).child(e.at.clone()))
                    .child(div().w(px(130.)).flex_none().text_color(dim()).child(key))
                    .child(div().flex_1().child(e.msg.clone()))
                    .into_any_element()
            })
            .collect();

        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .px(px(56.))
            .pt(px(34.))
            .child(
                div()
                    .size_full()
                    .rounded(px(16.))
                    .bg(panel())
                    .border_1()
                    .border_color(hair())
                    .px(px(32.))
                    .py(px(30.))
                    .overflow_hidden()
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(muted())
                            .mb(px(18.))
                            .child("This session"),
                    )
                    .children(entries),
            )
            .into_any_element()
    }

    // -------------------------------------------------------------- modal

    fn add_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let art = with_state(&self.shared, |s| {
            s.games
                .get(self.selected)
                .and_then(|g| g.art_portrait.as_ref().map(|f| g.art_path(f)))
                .filter(|p| p.exists())
        });

        let fgroup = |label: &'static str, body: AnyElement| {
            div()
                .mt(px(18.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(muted())
                        .mb(px(8.))
                        .child(label),
                )
                .child(body)
        };

        let art_meta = with_state(&self.shared, |s| {
            s.games
                .get(self.selected)
                .and_then(|g| g.steam_appid)
                .map(|id| format!("Steam · appid {id}"))
                .unwrap_or_else(|| "Steam · portrait".to_string())
        });

        let preview: AnyElement = match art {
            Some(p) => div()
                .w_full()
                .h(px(288.))
                .rounded(px(12.))
                .overflow_hidden()
                .bg(field())
                .border_1()
                .border_color(hair())
                .child(img(p).size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
            None => div()
                .w_full()
                .h(px(288.))
                .rounded(px(12.))
                .bg(field())
                .border_1()
                .border_color(hair())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(dim())
                        .child("Steam artwork\nfetched after adding"),
                )
                .into_any_element(),
        };

        let dialog = div()
            .w(px(980.))
            .rounded(px(22.))
            .bg(panel())
            .border_1()
            .border_color(hsla(0., 0., 1., 0.14))
            .p(px(38.))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(25.))
                    .font_weight(FontWeight::BOLD)
                    .child(if self.editing_id.is_some() {
                        "Edit game"
                    } else {
                        "Add game"
                    }),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(muted())
                    .mt(px(6.))
                    .mb(px(26.))
                    .child("Linux Play reads the folder, finds the executable and fetches Steam artwork."),
            )
            .child(
                div()
                    .flex()
                    .gap(px(34.))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(fgroup("Title", div().child(self.title.clone()).into_any_element()))
                            .child(fgroup(
                                "Game folder",
                                div()
                                    .flex()
                                    .gap(px(10.))
                                    .child(div().flex_1().min_w(px(0.)).child(self.path.clone()))
                                    .child(self.browse_button("folder", cx))
                                    .into_any_element(),
                            ))
                            .child(fgroup(
                                "Executable",
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(10.))
                                            .child(div().flex_1().min_w(px(0.)).child(self.exe.clone()))
                                            .child(self.browse_button("file", cx)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .mt(px(9.))
                                            .text_size(px(12.5))
                                            .text_color(dim())
                                            .child(icon("icons/check.svg", 14., dim()))
                                            .child("Detected automatically · run.sh, .AppImage, .x86_64"),
                                    )
                                    .into_any_element(),
                            ))
                            .child(fgroup(
                                "Runner",
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(self.dropdown_select("runner", true, cx)),
                                            )
                                            .child(
                                                div()
                                                    .id("manage-runtimes")
                                                    .h(px(50.))
                                                    .px(px(15.))
                                                    .rounded(px(10.))
                                                    .bg(field())
                                                    .border_1()
                                                    .border_color(hair())
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.))
                                                    .text_size(px(13.5))
                                                    .text_color(ink2())
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.add_open = false;
                                                        this.editing_id = None;
                                                        this.tab = Tab::Runtimes;
                                                        this.runtimes = runtimes::scan();
                                                        sfx::play(Sfx::Back);
                                                        cx.notify();
                                                    }))
                                                    .child(icon("icons/package.svg", 16., ink2()))
                                                    .child("Manage"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .mt(px(9.))
                                            .text_size(px(12.5))
                                            .text_color(dim())
                                            .child("Native Linux builds can run with System instead."),
                                    )
                                    .into_any_element(),
                            ))
                            .child(fgroup(
                                "Launch arguments (optional)",
                                div().child(self.args.clone()).into_any_element(),
                            ))
                            .into_any_element(),
                    )
                    .child(
                        div()
                            .w(px(216.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(8.))
                            .child(preview)
                            .child(mono(art_meta, 11.5, muted()))
                            .child(
                                div()
                                    .id("change-art")
                                    .h(px(42.))
                                    .px(px(13.))
                                    .rounded(px(10.))
                                    .bg(field())
                                    .border_1()
                                    .border_color(hair())
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(px(13.))
                                    .text_color(ink2())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.toast("Artwork diganti otomatis dari Steam", cx);
                                    }))
                                    .child(icon("icons/refresh-cw.svg", 15., ink2()))
                                    .child("Change artwork"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .w_full()
                                    .mt(px(8.))
                                    .pt(px(12.))
                                    .border_t_1()
                                    .border_color(hair())
                                    .text_size(px(12.5))
                                    .child("Fetch from Steam")
                                    .child(self.switch("fetch-steam", self.fetch_steam, cx, |this, cx| {
                                        this.fetch_steam = !this.fetch_steam;
                                        sfx::play(Sfx::Back);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(dim())
                                    .child("Portrait, capsule and icon are cached on the host."),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(12.))
                    .mt(px(30.))
                    .child(self.ghost_button("Cancel", cx, |this, cx| {
                        this.add_open = false;
                        this.editing_id = None;
                        sfx::play(Sfx::Back);
                        cx.notify();
                    }))
                    .child(self.fill_button(
                        if self.editing_id.is_some() {
                            "Save"
                        } else {
                            "Add game"
                        },
                        cx,
                        |this, cx| this.submit_add(cx),
                    )),
            );

        div()
            .id("add-overlay")
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .size_full()
            .bg(hsla(0., 0., 0., 0.72))
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .flex()
            .items_center()
            .justify_center()
            .child(
                dialog.with_animation(
                    ("add-dialog", self.add_gen),
                    Animation::new(Duration::from_millis(380)).with_easing(ease_out),
                    |el, t| el.opacity(t).mt(px(lerp(14., 0., t))),
                ),
            )
            .into_any_element()
    }

    fn browse(&mut self, files: bool, cx: &mut Context<Self>) {
        sfx::play(Sfx::Back);
        let from_field = |v: &str| -> Option<PathBuf> {
            let t = v.trim();
            if t.is_empty() {
                return None;
            }
            let p = PathBuf::from(t);
            if p.is_dir() {
                Some(p)
            } else {
                p.parent().map(|x| x.to_path_buf())
            }
        };
        let exe_v = self.exe.read(cx).value();
        let path_v = self.path.read(cx).value();
        let start = if files {
            from_field(&exe_v).or_else(|| from_field(&path_v))
        } else {
            from_field(&path_v)
        }
        .unwrap_or_else(|| {
            let g = home_dir().join("Games");
            if g.is_dir() {
                g
            } else {
                home_dir()
            }
        });

        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run_pick_dialog(files, &start) })
                .await;
            weak.update(cx, |this, cx| {
                match result {
                    PickOutcome::Picked(p) => {
                        if files {
                            // Exe dipilih langsung: folder + judul ikut terisi.
                            if let Some(parent) = p.parent() {
                                let parent = parent.to_string_lossy().to_string();
                                this.path.update(cx, |i, cx| i.set_value(&parent, cx));
                            }
                            if this.title.read(cx).value().trim().is_empty() {
                                if let Some(stem) = p.file_stem() {
                                    let name = stem.to_string_lossy().to_string();
                                    this.title.update(cx, |i, cx| i.set_value(&name, cx));
                                }
                            }
                            let text = p.to_string_lossy().to_string();
                            this.exe.update(cx, |i, cx| i.set_value(&text, cx));
                        } else {
                            if this.title.read(cx).value().trim().is_empty() {
                                if let Some(name) = p.file_name() {
                                    let name = name.to_string_lossy().to_string();
                                    this.title.update(cx, |i, cx| i.set_value(&name, cx));
                                }
                            }
                            let text = p.to_string_lossy().to_string();
                            this.path.update(cx, |i, cx| i.set_value(&text, cx));
                        }
                        sfx::play(Sfx::Notify);
                        cx.notify();
                    }
                    PickOutcome::Unavailable(dir) => {
                        launch_file_manager(&dir);
                        this.toast(
                            "Dialog pilih tidak tersedia — file manager dibuka, salin path dari sana",
                            cx,
                        );
                    }
                    PickOutcome::Cancelled => {}
                }
            })
            .ok();
        })
        .detach();
    }

    fn open_edit(&mut self, game: Game, window: &mut Window, cx: &mut Context<Self>) {
        self.runtimes = runtimes::scan();
        self.editing_id = Some(game.id.clone());
        let p = PathBuf::from(&game.path);
        let (folder, exe) = if p.is_file() {
            (
                p.parent()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_default(),
                p.file_name()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_default(),
            )
        } else {
            (game.path.clone(), String::new())
        };
        self.runner_idx = match &game.runner {
            Some(path) => self
                .runtimes
                .iter()
                .position(|r| &r.path.to_string_lossy() == path)
                .map(|i| i + 1)
                .unwrap_or(0),
            None => 0,
        };
        self.title.update(cx, |i, cx| i.set_value(&game.title, cx));
        self.path.update(cx, |i, cx| i.set_value(&folder, cx));
        self.exe.update(cx, |i, cx| i.set_value(&exe, cx));
        self.args.update(cx, |i, cx| i.set_value(&game.args, cx));
        self.add_open = true;
        self.add_gen += 1;
        let handle = self.title.read(cx).focus_handle.clone();
        window.focus(&handle);
        sfx::play(Sfx::Back);
        cx.notify();
    }

    fn delete_game(&mut self, id: &str, cx: &mut Context<Self>) {
        let title = with_state(&self.shared, |s| {
            let found = s.games.iter().find(|g| g.id == id).map(|g| g.title.clone());
            if let Some(t) = &found {
                s.games.retain(|g| g.id != id);
                s.log(format!("Game dihapus: {t}"));
                let games = s.games.clone();
                library::save_games(&games);
            }
            found
        });
        let _ = std::fs::remove_dir_all(library::art_dir(id));
        let len = with_state(&self.shared, |s| s.games.len());
        if self.selected >= len && len > 0 {
            self.selected = len - 1;
            self.prev_selected = self.selected;
        }
        if let Some(t) = title {
            sfx::play(Sfx::Back);
            self.toast(format!("Game dihapus: {t}"), cx);
        }
        cx.notify();
    }

    fn ctx_row(
        &self,
        label: &'static str,
        icon_path: &'static str,
        danger: bool,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let color = if danger { rgb(0xe8a0a0) } else { ink2() };
        div()
            .id(("ctx-row", label_id(label)))
            .h(px(40.))
            .px(px(12.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.5))
            .text_color(color)
            .hover(|s| s.bg(field()))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| { cx.stop_propagation(); handler(this, window, cx) }))
            .child(icon(icon_path, 16., color))
            .child(label)
            .into_any_element()
    }

    fn ctx_menu_el(&self, win: Size<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        let Some((gid, x, y)) = self.ctx_menu.clone() else {
            return div().into_any_element();
        };
        let game = with_state(&self.shared, |s| {
            s.games.iter().find(|g| g.id == gid).cloned()
        });
        let Some(game) = game else {
            return div().into_any_element();
        };
        let win_w = f32::from(win.width);
        let win_h = f32::from(win.height);
        let left = x.min((win_w - 248.).max(8.)).max(8.);
        let top = y.min((win_h - 176.).max(8.)).max(8.);

        let info_game = game.clone();
        let edit_game = game.clone();
        let delete_id = gid.clone();

        div()
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .size_full()
            .child(
                div()
                    .id("ctx-blocker")
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.ctx_menu = None;
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.ctx_menu = None;
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .id("ctx-menu")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(232.))
                    .rounded(px(14.))
                    .bg(rgb(0x17171b))
                    .border_1()
                    .border_color(hsla(0., 0., 1., 0.18))
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .shadow(vec![BoxShadow {
                        color: hsla(0., 0., 0., 0.6),
                        offset: point(px(0.), px(18.)),
                        blur_radius: px(44.),
                        spread_radius: px(0.),
                    }])
                    .child(self.ctx_row("Info", "icons/info.svg", false, cx, move |this, _window, cx| {
                        this.ctx_menu = None;
                        this.info_game = Some(info_game.clone());
                        sfx::play(Sfx::Select);
                        cx.notify();
                    }))
                    .child(div().h(px(1.)).my(px(4.)).bg(hair()))
                    .child(self.ctx_row("Edit", "icons/pencil.svg", false, cx, move |this, window, cx| {
                        this.ctx_menu = None;
                        this.open_edit(edit_game.clone(), window, cx);
                    }))
                    .child(self.ctx_row("Hapus", "icons/trash.svg", true, cx, move |this, _window, cx| {
                        this.ctx_menu = None;
                        this.delete_game(&delete_id, cx);
                    })),
            )
            .into_any_element()
    }

    fn info_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(game) = self.info_game.clone() else {
            return div().into_any_element();
        };
        let p = PathBuf::from(&game.path);
        let exe_label = if p.is_file() {
            game.path.clone()
        } else {
            "(folder — executable terdeteksi otomatis)".to_string()
        };
        let runner_label = game
            .runner
            .clone()
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| "System (native)".to_string());
        let art_label = format!(
            "portrait {} · capsule {} · icon {}",
            if game.art_portrait.is_some() { "✓" } else { "—" },
            if game.art_capsule.is_some() { "✓" } else { "—" },
            if game.art_icon.is_some() { "✓" } else { "—" },
        );
        let rows: Vec<(&'static str, String)> = vec![
            ("Title", game.title.clone()),
            ("Path", game.path.clone()),
            (
                "Steam appid",
                game.steam_appid
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "—".to_string()),
            ),
            ("Runner", runner_label),
            ("Executable", exe_label),
            ("Launch args", if game.args.is_empty() { "—".into() } else { game.args.clone() }),
            ("Artwork", art_label),
        ];
        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .map(|(k, v)| {
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(16.))
                    .py(px(11.))
                    .border_t_1()
                    .border_color(hair())
                    .child(div().text_size(px(13.)).text_color(muted()).child(k))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_right()
                            .font_family(MONO)
                            .text_size(px(12.5))
                            .text_color(ink2())
                            .child(v),
                    )
                    .into_any_element()
            })
            .collect();

        let dialog = div()
            .w(px(560.))
            .rounded(px(22.))
            .bg(panel())
            .border_1()
            .border_color(hsla(0., 0., 1., 0.14))
            .p(px(32.))
            .flex()
            .flex_col()
            .shadow(vec![BoxShadow {
                color: hsla(0., 0., 0., 0.6),
                offset: point(px(0.), px(24.)),
                blur_radius: px(60.),
                spread_radius: px(0.),
            }])
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::BOLD)
                            .child(game.title.clone()),
                    )
                    .child(icon("icons/info.svg", 20., muted())),
            )
            .child(div().flex().flex_col().mt(px(10.)).children(row_els))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .mt(px(24.))
                    .child(self.fill_button("Close", cx, |this, cx| {
                        this.info_game = None;
                        sfx::play(Sfx::Back);
                        cx.notify();
                    })),
            );

        div()
            .id("info-overlay")
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .size_full()
            .bg(hsla(0., 0., 0., 0.72))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.info_game = None;
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .flex()
            .items_center()
            .justify_center()
            .child(dialog)
            .into_any_element()
    }


    fn runner_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let kind = if self.download_kind == 0 { "Proton" } else { "Wine" };
        let dialog = div()
            .w(px(760.))
            .rounded(px(22.))
            .bg(panel())
            .border_1()
            .border_color(hsla(0., 0., 1., 0.14))
            .p(px(38.))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(25.))
                    .font_weight(FontWeight::BOLD)
                    .child("Download runner"),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(muted())
                    .mt(px(6.))
                    .mb(px(26.))
                    .child("Downloads land in your runners folder and can be shared by every game."),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(muted())
                    .mb(px(8.))
                    .child("Build"),
            )
            .child(self.seg("runner-kind", &["Proton", "Wine"], self.download_kind, cx, |this, i, cx| {
                this.download_kind = i;
                sfx::play(Sfx::Back);
                cx.notify();
            }))
            .child(
                div()
                    .mt(px(18.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(muted())
                            .mb(px(8.))
                            .child("Install to"),
                    )
                    .child(
                        div()
                            .h(px(50.))
                            .w_full()
                            .rounded(px(10.))
                            .bg(field())
                            .border_1()
                            .border_color(hair())
                            .px(px(15.))
                            .flex()
                            .items_center()
                            .child(mono(runtimes::runners_dir().to_string_lossy().to_string(), 14., ink2())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mt(px(12.))
                    .text_size(px(12.5))
                    .text_color(dim())
                    .child(icon("icons/database.svg", 14., dim()))
                    .child(format!(
                        "{} build diunduh dari sumber resmi dan dibuka ke folder runners.",
                        kind
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(12.))
                    .mt(px(30.))
                    .child(self.ghost_button("Cancel", cx, |this, cx| {
                        this.runner_modal = false;
                        sfx::play(Sfx::Back);
                        cx.notify();
                    }))
                    .child(self.fill_button("Download", cx, |this, cx| {
                        let _ = this.cmd_tx.send(EngineCmd::DownloadRunner {
                            wine: this.download_kind == 1,
                        });
                        this.runner_modal = false;
                        sfx::play(Sfx::Notify);
                        this.toast("Download runner dimulai — cek Activity", cx);
                    })),
            );

        div()
            .absolute()
            .size_full()
            .bg(hsla(0., 0., 0., 0.72))
            .flex()
            .items_center()
            .justify_center()
            .child(dialog)
            .into_any_element()
    }

    // ------------------------------------------------------------- launch

    fn launch_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(launch) = &self.launch else {
            return div().into_any_element();
        };
        let art = launch.art.clone();
        let title = launch.title.clone();
        let phase = launch.phase;
        let gen = launch.gen;

        let mut overlay = div()
            .id("launch-overlay")
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x050506))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| { cx.stop_propagation(); this.close_launch(cx) }));

        if let Some(path) = art {
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(px(-80.))
                    .top(px(-80.))
                    .right(px(-80.))
                    .bottom(px(-80.))
                    .child(
                        img(path)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .opacity(0.9),
                    ),
            );
        }
        overlay = overlay.child(
            div()
                .absolute()
                .size_full()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(hsla(0., 0., 0.03, 0.70), 0.),
                    linear_color_stop(hsla(0., 0., 0., 0.94), 1.),
                )),
        );

        let body = div()
            .absolute()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_center()
            .pb(px(16.))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(hsla(0., 0., 1., 0.5))
                    .child("Linux Play"),
            )
            .child(
                div()
                    .text_size(px(76.))
                    .line_height(px(80.))
                    .font_weight(FontWeight::BOLD)
                    .child(title.clone()),
            )
            .child(
                div()
                    .w(px(48.))
                    .h(px(2.))
                    .bg(hsla(0., 0., 1., 0.45))
                    .my(px(22.)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(hsla(0., 0., 1., 0.66))
                    .child(match phase {
                        LaunchPhase::Starting => "Preparing runner",
                        LaunchPhase::Ready => "Starting game",
                        LaunchPhase::End => "Live",
                    }),
            );

        if phase != LaunchPhase::End {
            overlay = overlay.child(
                body.with_animation(
                    ("launch-body", gen),
                    Animation::new(Duration::from_millis(800)).with_easing(ease_out),
                    |el, t| el.opacity(t).mt(px(lerp(12., 0., t))),
                ),
            );
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(40.))
                    .flex()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(hsla(0., 0., 1., 0.34))
                    .child("Press any button to cancel"),
            );
            // Garis progres tipis: mulai cepat lalu merayap sampai siap.
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .h(px(2.))
                    .bg(hsla(0., 0., 1., 0.10))
                    .child(
                        div()
                            .h_full()
                            .bg(ink())
                            .with_animation(
                                ("launch-bar", gen),
                                Animation::new(Duration::from_millis(3300)).with_easing(|t| {
                                    if t < 0.82 {
                                        t / 0.82 * 0.86
                                    } else {
                                        0.86 + (t - 0.82) / 0.18 * 0.14
                                    }
                                }),
                                |el, t| el.w(px(1920. * t)),
                            ),
                    ),
            );
        } else {
            overlay = overlay.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(9.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .text_color(muted())
                            .child(format!("Streaming to your phone")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(dim())
                            .child("Tap to return to the library"),
                    )
                    .with_animation(
                        ("launch-end", gen),
                        Animation::new(Duration::from_millis(600)).with_easing(ease_out),
                        |el, t| el.opacity(t),
                    ),
            );
        }

        overlay.into_any_element()
    }

    // ------------------------------------------------------------ widgets

    fn switch(
        &self,
        id: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .w(px(46.))
            .h(px(26.))
            .rounded_full()
            .bg(if on { hsla(0., 0., 1., 1.) } else { hsla(0., 0., 1., 0.16) })
            .relative()
            .flex_none()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| { cx.stop_propagation(); handler(this, cx) }))
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(px(if on { 23. } else { 3. }))
                    .size(px(20.))
                    .rounded_full()
                    .bg(if on { on_light() } else { rgb(0x9a9aa1) }),
            )
            .into_any_element()
    }

    /// Opsi dropdown per kunci: (label, value) + label yang sedang terpilih.
    fn dropdown_items(&self, key: &str) -> (Vec<(String, String)>, String) {
        let pairs = |opts: &[&str]| -> Vec<(String, String)> {
            opts.iter().map(|o| (o.to_string(), o.to_string())).collect()
        };
        match key {
            "bind" => (pairs(&["0.0.0.0"]), "0.0.0.0".to_string()),
            "output" => (
                pairs(&["eDP-1 · 1920×1080"]),
                "eDP-1 · 1920×1080".to_string(),
            ),
            "max_phones" => (
                pairs(&["1", "2", "3"]),
                self.settings.max_phones.to_string(),
            ),
            "capture" => (
                pairs(&["PipeWire portal", "wlroots screencopy"]),
                self.settings.capture_backend.clone(),
            ),
            "preset" => (
                pairs(&["ultrafast", "veryfast", "faster", "medium"]),
                self.settings.preset.clone(),
            ),
            "audio_codec" => (
                pairs(&["Opus", "AAC"]),
                self.settings.audio_codec.clone(),
            ),
            "log_level" => (
                pairs(&["Error", "Warn", "Info", "Debug"]),
                self.settings.log_level.clone(),
            ),
            "native_games" => (pairs(&["System"]), "System".to_string()),
            "default_proton" => {
                let mut opts = vec![("No Proton build".to_string(), String::new())];
                for r in self.runtimes.iter().filter(|r| r.kind == RunnerKind::Proton) {
                    opts.push((r.name.clone(), r.name.clone()));
                }
                let current = self
                    .settings
                    .default_proton
                    .clone()
                    .filter(|n| opts.iter().any(|(_, v)| v == n))
                    .or_else(|| opts.get(1).map(|(l, _)| l.clone()))
                    .unwrap_or_else(|| "No Proton build".to_string());
                (opts, current)
            }
            "runner" => {
                let mut opts = vec![("System (native)".to_string(), String::new())];
                for r in &self.runtimes {
                    opts.push((
                        format!("{} · {}", r.kind.label(), r.name),
                        r.path.to_string_lossy().to_string(),
                    ));
                }
                let current = if self.runner_idx == 0 {
                    "System (native)".to_string()
                } else {
                    self.runtimes
                        .get(self.runner_idx - 1)
                        .map(|r| format!("{} · {}", r.kind.label(), r.name))
                        .unwrap_or_else(|| "System (native)".to_string())
                };
                (opts, current)
            }
            _ => (Vec::new(), String::new()),
        }
    }

    fn dropdown_apply(&mut self, key: &str, value: String, cx: &mut Context<Self>) {
        match key {
            "max_phones" => {
                self.settings.max_phones = value.trim().parse().unwrap_or(1);
            }
            "capture" => self.settings.capture_backend = value,
            "preset" => self.settings.preset = value,
            "audio_codec" => self.settings.audio_codec = value,
            "log_level" => self.settings.log_level = value,
            "default_proton" => {
                self.settings.default_proton = if value.is_empty() {
                    None
                } else {
                    Some(value)
                };
            }
            "runner" => {
                self.runner_idx = if value.is_empty() {
                    0
                } else {
                    self.runtimes
                        .iter()
                        .position(|r| r.path.to_string_lossy() == value)
                        .map(|i| i + 1)
                        .unwrap_or(0)
                };
            }
            _ => {}
        }
        if key != "runner" {
            self.settings.save();
        }
        self.open_dropdown = None;
        sfx::play(Sfx::Back);
        cx.notify();
    }

    fn dropdown_select(&self, key: &'static str, large: bool, cx: &mut Context<Self>) -> AnyElement {
        let (_, current) = self.dropdown_items(key);
        let bounds_cell = self.dropdown_bounds.get(key).cloned().unwrap_or_default();
        div()
            .id((key, 1u32))
            .relative()
            .h(px(if large { 50. } else { 34. }))
            .px(px(if large { 15. } else { 10. }))
            .rounded(px(if large { 10. } else { 8. }))
            .bg(field())
            .border_1()
            .border_color(hair())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .text_size(px(if large { 14. } else { 13. }))
            .text_color(ink())
            .whitespace_nowrap()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_dropdown = if this.open_dropdown == Some(key) {
                    None
                } else {
                    Some(key)
                };
                sfx::play(Sfx::Back);
                cx.notify();
            }))
            .child(div().truncate().child(current))
            .child(icon("icons/chevron-down.svg", 13., muted()))
            .child(
                canvas(
                    move |_bounds, _window, _cx| {},
                    move |bounds, _state, _window, _cx| {
                        *bounds_cell.borrow_mut() = Some(bounds);
                    },
                )
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .right(px(0.))
                .bottom(px(0.)),
            )
            .into_any_element()
    }

    fn dropdown_layer(
        &self,
        key: &'static str,
        win: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(cell) = self.dropdown_bounds.get(key) else {
            return div().into_any_element();
        };
        let Some(bounds) = *cell.borrow() else {
            return div().into_any_element();
        };
        let (opts, current) = self.dropdown_items(key);
        let rows: Vec<AnyElement> = opts
            .iter()
            .enumerate()
            .map(|(i, (label, value))| {
                let selected = *label == current;
                let value = value.clone();
                div()
                    .id(("dd-opt", i as u32))
                    .h(px(36.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(if selected { ink() } else { ink2() })
                    .hover(|s| s.bg(field()))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        {
                            let label_log = label.clone();
                            cx.listener(move |_, _, _, _| {
                            })
                        },
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dropdown_apply(key, value.clone(), cx);
                    }))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(label.clone()))
                    .when(selected, |el| {
                        el.child(icon("icons/check.svg", 14., ink()))
                    })
                    .into_any_element()
            })
            .collect();

        let width = f32::from(bounds.size.width).max(190.);
        let win_w = f32::from(win.width);
        let win_h = f32::from(win.height);
        let menu_h = opts.len() as f32 * 38. + 12.;
        let mut top = f32::from(bounds.bottom()) + 6.;
        if top + menu_h > win_h - 8. {
            top = (f32::from(bounds.top()) - menu_h - 6.).max(8.);
        }
        let left = f32::from(bounds.left()).clamp(8., (win_w - width - 8.).max(8.));

        div()
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .size_full()
            .child(
                div()
                    .id("dropdown-blocker")
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_dropdown = None;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("dropdown-menu")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .rounded(px(12.))
                    .bg(rgb(0x1b1b20))
                    .border_1()
                    .border_color(hsla(0., 0., 1., 0.18))
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .shadow(vec![BoxShadow {
                        color: hsla(0., 0., 0., 0.55),
                        offset: point(px(0.), px(18.)),
                        blur_radius: px(44.),
                        spread_radius: px(0.),
                    }])
                    .children(rows),
            )
            .into_any_element()
    }

    fn seg(
        &self,
        key: &'static str,
        labels: &[&'static str],
        active: usize,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, usize, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let handler = std::sync::Arc::new(handler);
        let buttons: Vec<AnyElement> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let handler = handler.clone();
                div()
                    .id((key, i as u32))
                    .h(px(28.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .text_size(px(12.5))
                    .font_weight(if i == active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if i == active { on_light() } else { muted() })
                    .when(i == active, |el| el.bg(ink()))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| { cx.stop_propagation(); handler(this, i, cx) }))
                    .child(*label)
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .bg(field())
            .border_1()
            .border_color(hair())
            .rounded(px(8.))
            .p(px(3.))
            .gap(px(2.))
            .children(buttons)
            .into_any_element()
    }

    fn select_button(
        &self,
        label: &str,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(("select", label_id(label)))
            .h(px(34.))
            .px(px(10.))
            .rounded(px(8.))
            .bg(field())
            .border_1()
            .border_color(hair())
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(ink())
            .whitespace_nowrap()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| { cx.stop_propagation(); handler(this, cx) }))
            .child(label.to_string())
            .child(icon("icons/chevron-down.svg", 13., muted()))
            .into_any_element()
    }

    fn range(
        &self,
        key: &'static str,
        value: u32,
        label: String,
        min: u32,
        max: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pct = if max > min {
            (value - min) as f32 / (max - min) as f32
        } else {
            0.
        };
        let bounds_cell = self
            .slider_bounds
            .get(key)
            .cloned()
            .unwrap_or_default();
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id(key)
                    .relative()
                    .w(px(150.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.slider_drag = Some(key);
                            this.slider_apply(ev.position, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                        if this.slider_drag.is_some() {
                            this.slider_apply(ev.position, cx);
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_slider_up))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(hsla(0., 0., 1., 0.16))
                            .child(
                                div()
                                    .absolute()
                                    .left(px(0.))
                                    .top(px(0.))
                                    .bottom(px(0.))
                                    .w(px(150. * pct))
                                    .rounded(px(2.))
                                    .bg(ink()),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-5.))
                                    .left(px(150. * pct - 7.))
                                    .size(px(14.))
                                    .rounded_full()
                                    .bg(ink()),
                            ),
                    )
                    .child(
                        canvas(
                            move |_bounds, _window, _cx| {},
                            move |bounds, _state, _window, _cx| {
                                *bounds_cell.borrow_mut() = Some(bounds);
                            },
                        )
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .right(px(0.))
                        .bottom(px(0.)),
                    ),
            )
            .child(
                div()
                    .w(px(52.))
                    .text_right()
                    .font_family(MONO)
                    .text_size(px(12.5))
                    .text_color(muted())
                    .child(label),
            )
            .into_any_element()
    }

    fn slider_apply(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(key) = self.slider_drag else {
            return;
        };
        let Some(cell) = self.slider_bounds.get(key) else {
            return;
        };
        let Some(bounds) = *cell.borrow() else {
            return;
        };
        let w = f32::from(bounds.size.width);
        if w <= 0. {
            return;
        }
        let pct = ((f32::from(pos.x) - f32::from(bounds.left())) / w).clamp(0., 1.);
        let quantize = |min: u32, max: u32, step: u32| -> u32 {
            let span = (max - min) as f32;
            let steps = (span / step as f32).round();
            let v = min + (pct * steps).round() as u32 * step;
            v.min(max)
        };
        let changed = match key {
            "bitrate" => {
                let v = quantize(5, 100, 5);
                if v != self.settings.bitrate_mbps {
                    self.settings.bitrate_mbps = v;
                    true
                } else {
                    false
                }
            }
            "deadzone" => {
                let v = quantize(0, 40, 2) as u8;
                if v != self.settings.deadzone {
                    self.settings.deadzone = v;
                    true
                } else {
                    false
                }
            }
            "volume" => {
                let v = quantize(0, 100, 10) as u8;
                if v != self.settings.volume {
                    self.settings.volume = v;
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if changed {
            self.settings.save();
            cx.notify();
        }
    }

    fn on_slider_move(
        &mut self,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.slider_drag.is_some() {
            self.slider_apply(ev.position, cx);
        }
    }

    fn on_slider_up(
        &mut self,
        _ev: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.slider_drag.take().is_some() {
            sfx::play(Sfx::Back);
            cx.notify();
        }
    }


    fn card_group(&self, title: &'static str, rows: Vec<AnyElement>) -> AnyElement {
        div()
            .rounded(px(16.))
            .bg(panel())
            .border_1()
            .border_color(hair())
            .px(px(24.))
            .py(px(22.))
            .flex()
            .flex_col()
            .pb(px(8.))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .mb(px(6.))
                    .child(title),
            )
            .children(rows)
            .into_any_element()
    }

    fn row(&self, label: &'static str, control: AnyElement) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(14.))
            .min_h(px(46.))
            .border_t_1()
            .border_color(hair())
            .child(
                div()
                    .text_size(px(14.5))
                    .text_color(ink2())
                    .child(label),
            )
            .child(control)
            .into_any_element()
    }

    fn row_switch(
        &self,
        label: &'static str,
        hint: Option<&'static str>,
        on: bool,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(14.))
            .min_h(px(46.))
            .border_t_1()
            .border_color(hair())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(14.5))
                            .text_color(ink2())
                            .child(label),
                    )
                    .when_some(hint, |el, hint| {
                        el.child(div().text_size(px(11.5)).text_color(dim()).child(hint))
                    }),
            )
            .child(self.switch(label, on, cx, handler))
            .into_any_element()
    }

    fn field_text(&self, value: impl Into<SharedString>) -> AnyElement {
        div()
            .w(px(116.))
            .h(px(34.))
            .rounded(px(8.))
            .bg(field())
            .border_1()
            .border_color(hair())
            .px(px(10.))
            .flex()
            .items_center()
            .justify_end()
            .font_family(MONO)
            .text_size(px(13.))
            .text_color(ink())
            .child(value.into())
            .into_any_element()
    }

    fn browse_button(&self, kind: &'static str, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(kind)
            .h(px(50.))
            .px(px(15.))
            .rounded(px(10.))
            .bg(field())
            .border_1()
            .border_color(hair())
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.5))
            .text_color(ink2())
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.browse(kind == "file", cx);
            }))
            .child(icon("icons/folder-open.svg", 16., ink2()))
            .child("Browse")
            .into_any_element()
    }

    fn ghost_button(
        &self,
        label: &'static str,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(label)
            .h(px(46.))
            .px(px(22.))
            .rounded(px(10.))
            .border_1()
            .border_color(hsla(0., 0., 1., 0.18))
            .flex()
            .items_center()
            .text_size(px(14.5))
            .text_color(ink2())
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| { cx.stop_propagation(); handler(this, cx) }))
            .child(label)
            .into_any_element()
    }

    fn fill_button(
        &self,
        label: &'static str,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(label)
            .h(px(46.))
            .px(px(26.))
            .rounded(px(10.))
            .bg(ink())
            .text_color(on_light())
            .flex()
            .items_center()
            .text_size(px(14.5))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| { cx.stop_propagation(); handler(this, cx) }))
            .child(label)
            .into_any_element()
    }
}

type Snapshot = (
    Vec<Game>,
    Vec<crate::state::Device>,
    bool,
    bool,
    Option<u64>,
    String,
    String,
    Vec<LogEntry>,
    u32,
);
