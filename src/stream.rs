//! Streaming WebRTC: tangkap layar host (wlr-screencopy) -> encode H.264
//! (ffmpeg/libx264) -> str0m ke HP. Input dari HP (touch/controller)
//! masuk lewat data channel lalu disuntik sebagai virtual pointer/keyboard.
//!
//! Satu sesi aktif pada saat bersamaan; offer baru menghentikan sesi lama.

use std::io::{Read, Write};
use std::net::UdpSocket;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::{http::StatusCode, Json};
use serde_json::{json, Value};
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::sync::mpsc::UnboundedSender;
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_keyboard::{self, WlKeyboard},
    wl_pointer, 
    wl_output::{self, WlOutput},
    wl_registry::{self, WlRegistry},
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::{self, WlShmPool},
};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{Event as FrameEvent, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use crate::server::EngineCmd;
use crate::settings::HostSettings;
use crate::state::{with_state, Shared};

fn err(msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error": msg.into()})),
    )
}

// ---------------------------------------------------------------------------
// Offer / SDP
// ---------------------------------------------------------------------------

static ACTIVE_STOP: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();

fn stop_previous() -> Arc<AtomicBool> {
    let cell = ACTIVE_STOP.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().expect("poisoned");
    if let Some(old) = guard.take() {
        old.store(true, Ordering::Relaxed);
    }
    let stop = Arc::new(AtomicBool::new(false));
    *guard = Some(stop.clone());
    stop
}

pub async fn handle_offer(
    shared: &Shared,
    _cmd_tx: &UnboundedSender<EngineCmd>,
    body: Value,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let offer: SdpOffer =
        serde_json::from_value(body).map_err(|e| err(format!("offer tidak valid: {e}")))?;

    let settings = HostSettings::load();
    let fps = settings.fps.clamp(10, 120);
    let bitrate = (settings.bitrate_mbps * 1_000_000).clamp(1_000_000, 60_000_000);
    let preset = match settings.preset.as_str() {
        "ultrafast" | "veryfast" | "faster" | "medium" | "slow" => settings.preset.clone(),
        _ => "ultrafast".to_string(),
    };
    if settings.codec == "H.265" {
        eprintln!("[linux-play] Codec H.265 belum didukung encoder, memakai H.264");
    }

    let ip = crate::server::lan_ip();
    let socket = UdpSocket::bind(format!("{ip}:0"))
        .map_err(|e| err(format!("bind UDP gagal: {e}")))?;
    let local_addr = socket.local_addr().map_err(|e| err(e.to_string()))?;

    let mut rtc = RtcConfig::new().build(Instant::now());
    rtc.add_local_candidate(Candidate::host(local_addr, "udp").unwrap())
        .ok_or_else(|| err("add_local_candidate gagal"))?;
    let answer = rtc
        .sdp_api()
        .accept_offer(offer)
        .map_err(|e| err(format!("accept offer gagal: {e}")))?;
    let answer_json =
        serde_json::to_value(&answer).map_err(|e| err(format!("answer tidak valid: {e}")))?;

    let stop = stop_previous();
    let shared2 = shared.clone();
    with_state(shared, |s| s.stats.clients = 1);

    std::thread::spawn(move || {
        run_session(rtc, socket, stop, fps, bitrate, preset, shared2);
    });
    Ok(Json(answer_json))
}

fn run_session(
    mut rtc: Rtc,
    socket: UdpSocket,
    stop: Arc<AtomicBool>,
    fps: u32,
    bitrate: u32,
    preset: String,
    shared: Shared,
) {
    // Pipeline: capture -> raw frames -> ffmpeg -> AU (access units).
    let (raw_tx, raw_rx) = mpsc::sync_channel::<RawFrame>(3);
    let (au_tx, au_rx) = mpsc::sync_channel::<Vec<u8>>(32);
    let stop_cap = stop.clone();
    std::thread::spawn(move || capture_loop(raw_tx, stop_cap, fps));
    let stop_enc = stop.clone();
    std::thread::spawn(move || encoder_loop(raw_rx, au_tx, stop_enc, fps, bitrate, &preset));

    let input_tx = input_sender();
    let mut mid: Option<Mid> = None;
    let mut pt = None;
    let mut frame_idx: u64 = 0;
    let mut buf = vec![0u8; 2048];

    'outer: loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match rtc.poll_output() {
            Ok(Output::Transmit(t)) => {
                let _ = socket.send_to(&t.contents, t.destination);
                continue;
            }
            Ok(Output::Timeout(t)) => {
                let now = Instant::now();
                if mid.is_some() && pt.is_none() {
                    if let Some(w) = rtc.writer(mid.unwrap()) {
                        pt = w
                            .payload_params()
                            .find(|p| p.spec().codec == Codec::H264)
                            .map(|p| p.pt());
                    }
                }
                if let (Some(m), Some(p)) = (mid, pt) {
                    while let Ok(au) = au_rx.try_recv() {
                        if let Some(w) = rtc.writer(m) {
                            let ts_us = frame_idx * 1_000_000 / fps as u64;
                            let _ = w.write(p, now, MediaTime::from_micros(ts_us), au);
                            frame_idx += 1;
                        }
                    }
                }
                if t <= now {
                    let _ = rtc.handle_input(Input::Timeout(now));
                    continue;
                }
                let wait = (t - now).min(Duration::from_millis(20));
                let _ = socket.set_read_timeout(Some(wait));
                match socket.recv_from(&mut buf) {
                    Ok((n, src)) => {
                        if let Ok(contents) = (&buf[..n]).try_into() {
                            let _ = rtc.handle_input(Input::Receive(
                                Instant::now(),
                                Receive {
                                    proto: Protocol::Udp,
                                    source: src,
                                    destination: socket.local_addr().unwrap(),
                                    contents,
                                },
                            ));
                        }
                    }
                    Err(_) => {
                        let _ = rtc.handle_input(Input::Timeout(Instant::now()));
                    }
                }
            }
            Ok(Output::Event(ev)) => match ev {
                Event::MediaAdded(m) => {
                    mid = Some(m.mid);
                }
                Event::ChannelData(cd) => {
                    forward_input(&cd.data, &input_tx);
                }
                Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                    break 'outer;
                }
                _ => {}
            },
            Err(_) => break,
        }
    }
    stop.store(true, Ordering::Relaxed);
    with_state(&shared, |s| s.stats.clients = 0);
}

// ---------------------------------------------------------------------------
// Input dari HP -> virtual pointer/keyboard
// ---------------------------------------------------------------------------

enum InputCmd {
    Key(String, bool),
    Abs(f32, f32),
    Rel(f32, f32),
    Button(String, bool),
    Wheel(f64),
    Pad(String, bool),
    PadAxis(String, f32, f32),
}

/// Petakan tombol gamepad ke kode keyboard (uinput gamepad belum bisa:
/// /dev/uinput root-only). Cukup untuk semua game PC.
fn pad_to_key(btn: &str) -> Option<&'static str> {
    Some(match btn {
        "A" => "Space",
        "B" => "Escape",
        "X" => "Tab",
        "Y" => "ShiftLeft",
        "LB" => "KeyQ",
        "RB" => "KeyE",
        "LT" => "KeyR",
        "RT" => "KeyF",
        "L3" => "ControlLeft",
        "R3" => "AltLeft",
        "Start" => "Enter",
        "Back" => "Escape",
        "Up" => "ArrowUp",
        "Down" => "ArrowDown",
        "Left" => "ArrowLeft",
        "Right" => "ArrowRight",
        _ => return None,
    })
}

fn forward_input(data: &[u8], tx: &mpsc::Sender<InputCmd>) {
    let Ok(v) = serde_json::from_slice::<Value>(data) else {
        return;
    };
    let t = v["t"].as_str().unwrap_or("");
    let cmd = match t {
        "key" => InputCmd::Key(
            v["code"].as_str().unwrap_or("").to_string(),
            v["down"].as_bool().unwrap_or(false),
        ),
        "abs" => InputCmd::Abs(
            v["x"].as_f64().unwrap_or(0.0) as f32,
            v["y"].as_f64().unwrap_or(0.0) as f32,
        ),
        "rel" => InputCmd::Rel(
            v["dx"].as_f64().unwrap_or(0.0) as f32,
            v["dy"].as_f64().unwrap_or(0.0) as f32,
        ),
        "click" => InputCmd::Button(
            v["btn"].as_str().unwrap_or("left").to_string(),
            v["down"].as_bool().unwrap_or(false),
        ),
        "wheel" => InputCmd::Wheel(v["dy"].as_f64().unwrap_or(0.0)),
        "pad" => InputCmd::Pad(
            v["btn"].as_str().unwrap_or("").to_string(),
            v["down"].as_bool().unwrap_or(false),
        ),
        "padaxis" => InputCmd::PadAxis(
            v["id"].as_str().unwrap_or("").to_string(),
            v["x"].as_f64().unwrap_or(0.0) as f32,
            v["y"].as_f64().unwrap_or(0.0) as f32,
        ),
        _ => return,
    };
    let _ = tx.send(cmd);
}

static INPUT_TX: OnceLock<Mutex<Option<mpsc::Sender<InputCmd>>>> = OnceLock::new();

fn input_sender() -> mpsc::Sender<InputCmd> {
    let cell = INPUT_TX.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().expect("poisoned");
    if let Some(tx) = guard.as_ref() {
        return tx.clone();
    }
    let (tx, rx) = mpsc::channel::<InputCmd>();
    std::thread::spawn(move || input_loop(rx));
    *guard = Some(tx.clone());
    tx
}

fn evdev_code(code: &str) -> Option<u32> {
    let c = match code {
        "Space" => 57,
        "Enter" | "NumpadEnter" => 28,
        "Escape" => 1,
        "Tab" => 15,
        "Backspace" => 14,
        "ShiftLeft" => 42,
        "ShiftRight" => 54,
        "ControlLeft" => 29,
        "ControlRight" => 97,
        "AltLeft" => 56,
        "AltRight" => 100,
        "ArrowUp" => 103,
        "ArrowDown" => 108,
        "ArrowLeft" => 105,
        "ArrowRight" => 106,
        "CapsLock" => 58,
        "MetaLeft" => 125,
        "MetaRight" => 126,
        "ContentUp" => 0,
        "Minus" => 12,
        "Equal" => 13,
        "BracketLeft" => 26,
        "BracketRight" => 27,
        "Semicolon" => 39,
        "Quote" => 40,
        "Backquote" => 41,
        "Comma" => 51,
        "Period" => 52,
        "Slash" => 53,
        "Backslash" => 43,
        _ => {
            if let Some(rest) = code.strip_prefix("Key") {
                if rest.len() == 1 {
                    let ch = rest.chars().next().unwrap();
                    return Some(match ch {
                        'A' => 30, 'B' => 48, 'C' => 46, 'D' => 32, 'E' => 18, 'F' => 33,
                        'G' => 34, 'H' => 35, 'I' => 23, 'J' => 36, 'K' => 37, 'L' => 38,
                        'M' => 50, 'N' => 49, 'O' => 24, 'P' => 25, 'Q' => 16, 'R' => 19,
                        'S' => 31, 'T' => 20, 'U' => 22, 'V' => 47, 'W' => 17, 'X' => 45,
                        'Y' => 21, 'Z' => 44,
                        _ => return None,
                    });
                }
                return None;
            }
            if let Some(rest) = code.strip_prefix("Digit") {
                if let Ok(d) = rest.parse::<u32>() {
                    return Some(if d == 0 { 11 } else { d + 1 });
                }
                return None;
            }
            if let Some(rest) = code.strip_prefix("F") {
                if let Ok(n) = rest.parse::<u32>() {
                    return match n {
                        1..=10 => Some(58 + n),
                        11 => Some(87),
                        12 => Some(88),
                        _ => None,
                    };
                }
                return None;
            }
            return None;
        }
    };
    if c == 0 {
        None
    } else {
        Some(c)
    }
}

struct InputState {
    pointer_mgr: Option<ZwlrVirtualPointerManagerV1>,
    keyboard_mgr: Option<ZwpVirtualKeyboardManagerV1>,
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<ZwlrVirtualPointerV1>,
    vkb: Option<ZwpVirtualKeyboardV1>,
    keymap: Option<(u32, OwnedFd, u32)>,
    out_w: u32,
    out_h: u32,
    start: Instant,
    caps_pointer: bool,
    caps_keyboard: bool,
    kb_keymap_applied: bool,
}

/// Clone fd keymap untuk dikirim ke virtual keyboard, selalu dari offset 0.
/// `try_clone` berbagi offset dengan fd asli, dan compositor bisa
/// meninggalkannya di akhir isi keymap — keymap kosong/gagal parse membuat
/// compositor menghancurkan resource virtual keyboard.
fn keymap_fd(fd: &OwnedFd) -> Option<OwnedFd> {
    let cloned = fd.try_clone().ok()?;
    unsafe {
        libc::lseek(cloned.as_raw_fd(), 0, libc::SEEK_SET);
    }
    Some(cloned)
}

impl InputState {
    fn time_ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
    fn try_create_devices(&mut self, qh: &QueueHandle<Self>) {
        // Device hanya dibuat setelah seat capabilities mengonfirmasi
        // pointer/keyboard ada — membuat lebih awal bisa ditolak compositor
        // dan merusak koneksi.
        if self.pointer.is_none() && self.caps_pointer {
            if let (Some(mgr), Some(seat)) = (&self.pointer_mgr, &self.seat) {
                self.pointer = Some(mgr.create_virtual_pointer(Some(seat), qh, ()));
            }
        }
        if self.vkb.is_none() && self.caps_keyboard {
            if let (Some(mgr), Some(seat)) = (&self.keyboard_mgr, &self.seat) {
                let kb = mgr.create_virtual_keyboard(seat, qh, ());
                self.vkb = Some(kb);
            }
        }
        if !self.kb_keymap_applied {
            if let (Some(kb), Some((fmt, fd, size))) = (&self.vkb, &self.keymap) {
                if let Some(fd2) = keymap_fd(fd) {
                    kb.keymap(*fmt, fd2.as_fd(), *size);
                    self.kb_keymap_applied = true;
                }
            }
        }
    }
}

impl Dispatch<WlRegistry, ()> for InputState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, version.min(7), qh, ()));
                }
                "wl_output" => {
                    let _o: WlOutput = registry.bind(name, version.min(4), qh, ());
                }
                "zwlr_virtual_pointer_manager_v1" if state.pointer_mgr.is_none() => {
                    state.pointer_mgr =
                        Some(registry.bind(name, version.min(1), qh, ()));
                }
                "zwp_virtual_keyboard_manager_v1" if state.keyboard_mgr.is_none() => {
                    state.keyboard_mgr =
                        Some(registry.bind(name, version.min(1), qh, ()));
                }
                _ => {}
            }
            state.try_create_devices(qh);
        }
    }
}

impl Dispatch<WlSeat, ()> for InputState {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let caps = match capabilities.into_result() {
                Ok(c) => c,
                Err(_) => return,
            };
            state.caps_pointer = caps.contains(wl_seat::Capability::Pointer);
            state.caps_keyboard = caps.contains(wl_seat::Capability::Keyboard);
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                if let Some(mgr) = &state.pointer_mgr {
                    state.pointer = Some(mgr.create_virtual_pointer(Some(seat), qh, ()));
                }
            }
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            state.try_create_devices(qh);
        }
    }
}

impl Dispatch<WlKeyboard, ()> for InputState {
    fn event(
        state: &mut Self,
        _kb: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap { format, fd, size } = event {
            let fmt: u32 = match format.into_result() {
                Ok(f) => f.into(),
                Err(_) => return,
            };
            if fmt == 0 {
                // NoKeymap: virtual keyboard tidak boleh dipakai kirim tombol.
                return;
            }
            let applied = if let Some(vkb) = &state.vkb {
                match keymap_fd(&fd) {
                    Some(fd2) => {
                        vkb.keymap(fmt, fd2.as_fd(), size);
                        true
                    }
                    None => false,
                }
            } else {
                false
            };
            state.kb_keymap_applied = applied;
            state.keymap = Some((fmt, fd, size));
            state.try_create_devices(qh);
        }
    }
}

impl Dispatch<WlOutput, ()> for InputState {
    fn event(
        state: &mut Self,
        _o: &WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Mode { width, height, .. } = event {
            if width > 0 && height > 0 {
                state.out_w = width as u32;
                state.out_h = height as u32;
            }
        }
    }
}

macro_rules! empty_dispatch {
    ($ty:ty) => {
        impl Dispatch<$ty, ()> for InputState {
            fn event(
                _state: &mut Self,
                _proxy: &$ty,
                _event: <$ty as wayland_client::Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    };
}
empty_dispatch!(ZwlrVirtualPointerV1);
empty_dispatch!(ZwlrVirtualPointerManagerV1);
empty_dispatch!(ZwpVirtualKeyboardManagerV1);
empty_dispatch!(ZwpVirtualKeyboardV1);

fn input_loop(rx: mpsc::Receiver<InputCmd>) {
    loop {
        match input_connect_run(&rx) {
            Ok(()) => break,
            Err(e) => {
                eprintln!("[linux-play] input: {e} — menyambung ulang…");
                std::thread::sleep(Duration::from_millis(800));
            }
        }
    }
}

fn input_connect_run(rx: &mpsc::Receiver<InputCmd>) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("Wayland tidak terhubung: {e}"))?;
    let mut queue = conn.new_event_queue::<InputState>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = InputState {
        pointer_mgr: None,
        keyboard_mgr: None,
        seat: None,
        keyboard: None,
        pointer: None,
        vkb: None,
        keymap: None,
        out_w: 1920,
        out_h: 1080,
        start: Instant::now(),
        caps_pointer: false,
        caps_keyboard: false,
        kb_keymap_applied: false,
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    // Tunggu pointer DAN keymap keyboard diterapkan ke virtual keyboard.
    // Berhenti di pointer saja membuat tombol pertama dikirim sebelum
    // keymap terpasang; compositor lalu memutus koneksi (broken pipe)
    // dan reconnect mengulang race yang sama. Pointer-only tetap lanjut.
    while Instant::now() < deadline
        && !(state.pointer.is_some()
            && (state.kb_keymap_applied || !state.caps_keyboard))
    {
        queue
            .blocking_dispatch(&mut state)
            .map_err(|e| format!("dispatch awal: {e}"))?;
    }
    state.try_create_devices(&qh);
    eprintln!(
        "[linux-play] input devices: pointer={} keyboard={} keymap={}",
        state.pointer.is_some(),
        state.vkb.is_some(),
        state.kb_keymap_applied
    );

    // Arah stick yang sedang tertekan (untuk mode keyboard fallback):
    // [kiri, kanan, atas, bawah] per id stick.
    let mut stick_dirs: std::collections::HashMap<String, [bool; 4]> =
        std::collections::HashMap::new();

    while let Ok(cmd) = rx.recv() {
        let t = state.time_ms();
        match cmd {
            InputCmd::Abs(x, y) => {
                if let Some(p) = &state.pointer {
                    let w = state.out_w.max(1);
                    let h = state.out_h.max(1);
                    p.motion_absolute(
                        t,
                        (x.clamp(0.0, 1.0) * w as f32) as u32,
                        (y.clamp(0.0, 1.0) * h as f32) as u32,
                        w,
                        h,
                    );
                    p.frame();
                }
            }
            InputCmd::Rel(dx, dy) => {
                if let Some(p) = &state.pointer {
                    p.motion(t, dx as f64, dy as f64);
                    p.frame();
                }
            }
            InputCmd::Button(btn, down) => {
                if let Some(p) = &state.pointer {
                    let code = match btn.as_str() {
                        "right" => 0x111,
                        "middle" => 0x112,
                        _ => 0x110,
                    };
                    p.button(
                        t,
                        code,
                        if down {
                            wl_pointer::ButtonState::Pressed.into()
                        } else {
                            wl_pointer::ButtonState::Released.into()
                        },
                    );
                    p.frame();
                }
            }
            InputCmd::Wheel(dy) => {
                if let Some(p) = &state.pointer {
                    p.axis(t, wl_pointer::Axis::VerticalScroll, dy * 30.0);
                    p.frame();
                }
            }
            InputCmd::Key(code, down) => {
                // Key hanya boleh dikirim setelah keymap terpasang;
                // selain itu compositor memutus koneksi (broken pipe).
                if let Some(kb) = state.vkb.as_ref().filter(|_| state.kb_keymap_applied) {
                    if let Some(ev) = evdev_code(&code) {
                        kb.key(
                            t,
                            ev,
                            if down {
                                wl_keyboard::KeyState::Pressed.into()
                            } else {
                                wl_keyboard::KeyState::Released.into()
                            },
                        );
                    }
                }
            }
            InputCmd::Pad(btn, down) => {
                if let (Some(kb), Some(name)) = (
                    state.vkb.as_ref().filter(|_| state.kb_keymap_applied),
                    pad_to_key(&btn),
                ) {
                    if let Some(ev) = evdev_code(name) {
                        kb.key(
                            t,
                            ev,
                            if down {
                                wl_keyboard::KeyState::Pressed.into()
                            } else {
                                wl_keyboard::KeyState::Released.into()
                            },
                        );
                    }
                }
            }
            InputCmd::PadAxis(id, x, y) => {
                if let Some(kb) = state.vkb.as_ref().filter(|_| state.kb_keymap_applied) {
                    let codes: [&str; 4] = if id == "stickR" {
                        ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]
                    } else {
                        ["KeyA", "KeyD", "KeyW", "KeyS"]
                    };
                    let desired = [x < -0.7, x > 0.7, y < -0.7, y > 0.7];
                    let prev = stick_dirs.entry(id).or_insert([false; 4]);
                    for i in 0..4 {
                        if desired[i] != prev[i] {
                            if let Some(ev) = evdev_code(codes[i]) {
                                kb.key(
                                    t,
                                    ev,
                                    if desired[i] {
                                        wl_keyboard::KeyState::Pressed.into()
                                    } else {
                                        wl_keyboard::KeyState::Released.into()
                                    },
                                );
                            }
                            prev[i] = desired[i];
                        }
                    }
                }
            }
        }
        conn.flush().map_err(|e| format!("flush: {e}"))?;
        queue
            .dispatch_pending(&mut state)
            .map_err(|e| format!("dispatch: {e}"))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Capture (wlr-screencopy) + encode (ffmpeg/libx264)
// ---------------------------------------------------------------------------

struct RawFrame {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

struct BufInfo {
    pool: WlShmPool,
    buffer: WlBuffer,
    fd: OwnedFd,
    w: u32,
    h: u32,
    stride: u32,
    format: wl_shm::Format,
}

struct CaptureState {
    manager: Option<ZwlrScreencopyManagerV1>,
    outputs: Vec<(WlOutput, Option<String>)>,
    output: Option<WlOutput>,
    shm: Option<WlShm>,
    frame: Option<ZwlrScreencopyFrameV1>,
    buf: Option<BufInfo>,
    ready: bool,
    failed: bool,
}

fn make_memfd(size: usize) -> Option<OwnedFd> {
    let name = b"linux-play-frame\0";
    let fd = unsafe { libc::memfd_create(name.as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    if unsafe { libc::ftruncate(fd, size as libc::off_t) } != 0 {
        unsafe { libc::close(fd) };
        return None;
    }
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn read_fd_at(fd: BorrowedFd<'_>, offset: usize, buf: &mut [u8]) -> bool {
    let mut done = 0usize;
    while done < buf.len() {
        let n = unsafe {
            libc::pread(
                fd.as_raw_fd(),
                buf[done..].as_mut_ptr() as *mut libc::c_void,
                buf.len() - done,
                (offset + done) as libc::off_t,
            )
        };
        if n <= 0 {
            return false;
        }
        done += n as usize;
    }
    true
}

impl Dispatch<WlRegistry, ()> for CaptureState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_output" => {
                    let o: WlOutput = registry.bind(name, version.min(4), qh, ());
                    state.outputs.push((o, None));
                }
                "wl_shm" if state.shm.is_none() => {
                    state.shm = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "zwlr_screencopy_manager_v1" if state.manager.is_none() => {
                    state.manager =
                        Some(registry.bind(name, version.min(3), qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for CaptureState {
    fn event(
        _state: &mut Self,
        _m: &ZwlrScreencopyManagerV1,
        _event: <ZwlrScreencopyManagerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlOutput, ()> for CaptureState {
    fn event(
        state: &mut Self,
        o: &WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            if let Some(entry) = state.outputs.iter_mut().find(|(p, _)| p == o) {
                entry.1 = Some(name);
            }
        }
    }
}

impl Dispatch<WlShm, ()> for CaptureState {
    fn event(
        _state: &mut Self,
        _s: &WlShm,
        _event: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlShmPool, ()> for CaptureState {
    fn event(
        _state: &mut Self,
        _p: &WlShmPool,
        _event: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlBuffer, ()> for CaptureState {
    fn event(
        _state: &mut Self,
        _b: &WlBuffer,
        _event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for CaptureState {
    fn event(
        state: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: FrameEvent,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            FrameEvent::Buffer { format, width, height, stride } => {
                let format = match format.into_result() {
                    Ok(f) => f,
                    Err(_) => {
                        state.failed = true;
                        return;
                    }
                };
                let (w, h, st) = (width.max(0) as u32, height.max(0) as u32, stride.max(0) as u32);
                let need_new = match &state.buf {
                    Some(b) => b.w != w || b.h != h || b.stride != st || b.format != format,
                    None => true,
                };
                if need_new {
                    if let Some(old) = state.buf.take() {
                        old.buffer.destroy();
                        old.pool.destroy();
                    }
                    if let Some(shm) = &state.shm {
                        let size = (st as usize) * (h as usize);
                        if let Some(fd) = make_memfd(size) {
                            let pool = shm.create_pool(fd.as_fd(), size as i32, qh, ());
                            let buffer = pool.create_buffer(0, w as i32, h as i32, st as i32, format, qh, ());
                            state.buf = Some(BufInfo {
                                pool,
                                buffer,
                                fd,
                                w,
                                h,
                                stride: st,
                                format,
                            });
                        }
                    }
                }
                if let Some(buf) = &state.buf {
                    frame.copy(&buf.buffer);
                }
            }
            FrameEvent::Ready { .. } => {
                state.ready = true;
            }
            FrameEvent::Failed => {
                state.failed = true;
            }
            FrameEvent::LinuxDmabuf { .. } => {}
            _ => {}
        }
    }
}

fn convert_frame(format: wl_shm::Format, raw: &[u8], w: u32, h: u32, stride: u32) -> Vec<u8> {
    use wl_shm::Format as F;
    let (w, h, st) = (w as usize, h as usize, stride as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    match format {
        F::Xrgb8888 | F::Argb8888 => {
            for row in raw.chunks(st).take(h) {
                for px in row[..w * 4].chunks_exact(4) {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
        }
        F::Xbgr8888 | F::Abgr8888 => {
            for row in raw.chunks(st).take(h) {
                out.extend_from_slice(&row[..w * 4]);
            }
        }
        F::Bgr888 => {
            for row in raw.chunks(st).take(h) {
                for px in row[..w * 3].chunks_exact(3) {
                    out.extend_from_slice(&[px[2], px[1], px[0], 255]);
                }
            }
        }
        F::Rgb888 => {
            for row in raw.chunks(st).take(h) {
                for px in row[..w * 3].chunks_exact(3) {
                    out.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
        _ => return Vec::new(),
    }
    out
}

fn capture_loop(tx: mpsc::SyncSender<RawFrame>, stop: Arc<AtomicBool>, fps: u32) {
    let conn = match Connection::connect_to_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[linux-play] capture: Wayland tidak terhubung: {e}");
            return;
        }
    };
    let mut queue = conn.new_event_queue::<CaptureState>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = CaptureState {
        manager: None,
        outputs: Vec::new(),
        output: None,
        shm: None,
        frame: None,
        buf: None,
        ready: false,
        failed: false,
    };
    while state.manager.is_none() || state.outputs.is_empty() || state.shm.is_none() {
        if queue.blocking_dispatch(&mut state).is_err() || stop.load(Ordering::Relaxed) {
            return;
        }
    }
    // Kumpulkan nama output (wl_output v4) lalu pilih layar laptop bila ada.
    let _ = queue.roundtrip(&mut state);
    let chosen = state
        .outputs
        .iter()
        .find(|(_, n)| n.as_deref() == Some("eDP-1"))
        .map(|(o, _)| o.clone())
        .or_else(|| state.outputs.first().map(|(o, _)| o.clone()));
    let Some(output) = chosen else {
        eprintln!("[linux-play] capture: tidak ada wl_output");
        return;
    };
    eprintln!(
        "[linux-play] capture output: {:?}",
        state
            .outputs
            .iter()
            .find(|(o, _)| o == &output)
            .and_then(|(_, n)| n.clone())
    );
    state.output = Some(output.clone());
    let manager = state.manager.clone().expect("manager");
    let interval = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
    let mut next_tick = Instant::now();

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if state.frame.is_none() {
            state.ready = false;
            state.failed = false;
            state.frame = Some(manager.capture_output(0, &output, &qh, ()));
        }
        if queue.blocking_dispatch(&mut state).is_err() {
            break;
        }
        if state.failed {
            state.frame = None;
            continue;
        }
        if state.ready {
            state.ready = false;
            if let Some(buf) = &state.buf {
                let need = (buf.stride as usize) * (buf.h as usize);
                let mut raw = vec![0u8; need];
                if read_fd_at(buf.fd.as_fd(), 0, &mut raw) {
                    let rgba = convert_frame(buf.format, &raw, buf.w, buf.h, buf.stride);
                    let (w, h) = (buf.w, buf.h);
                    if !rgba.is_empty() {
                        let _ = tx.try_send(RawFrame { w, h, data: rgba });
                    }
                }
            }
            if let Some(f) = state.frame.take() {
                f.destroy();
            }
            next_tick += interval;
            let now = Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }
    }
}

fn spawn_ffmpeg(w: u32, h: u32, fps: u32, bitrate: u32, preset: &str) -> Option<Child> {
    Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            &fps.to_string(),
            "-i",
            "-",
            "-an",
            "-c:v",
            "libx264",
            "-preset",
            preset,
            "-tune",
            "zerolatency",
            "-pix_fmt",
            "yuv420p",
            "-profile:v",
            "high",
            "-level",
            "4.2",
            "-b:v",
            &bitrate.to_string(),
            "-maxrate",
            &bitrate.to_string(),
            "-bufsize",
            &(bitrate / 2).to_string(),
            "-g",
            &fps.to_string(),
            "-keyint_min",
            &fps.to_string(),
            "-sc_threshold",
            "0",
            "-x264-params",
            "aud=1",
            "-f",
            "h264",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn encoder_reader(mut stdout: std::process::ChildStdout, tx: mpsc::SyncSender<Vec<u8>>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16384];
    let aud = [0x00u8, 0x00, 0x01, 0x09];
    loop {
        let n = match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        pending.extend_from_slice(&chunk[..n]);
        // Pecah AU pada penanda AUD (00 00 01 09). Pola 4-byte mengandung
        // pola 3-byte di offset+1, jadi cukup cari pola 3-byte.
        loop {
            let Some(first) = find_subslice(&pending, &aud) else {
                break;
            };
            let rest_start = first + 3;
            if rest_start >= pending.len() {
                break;
            }
            let Some(second_rel) = find_subslice(&pending[rest_start..], &aud) else {
                break;
            };
            let au_end = rest_start + second_rel;
            let au: Vec<u8> = pending.drain(..au_end).collect();
            let _ = tx.try_send(au);
        }
        if pending.len() > 8 * 1024 * 1024 {
            pending.clear();
        }
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

#[allow(unused_assignments)]
fn encoder_loop(
    rx: mpsc::Receiver<RawFrame>,
    au_tx: mpsc::SyncSender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    fps: u32,
    bitrate: u32,
    preset: &str,
) {
    let mut child: Option<Child> = None;
    let mut stdin: Option<std::process::ChildStdin> = None;
    let mut cur_dims = (0u32, 0u32);

    while let Ok(frame) = rx.recv() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if (frame.w, frame.h) != cur_dims {
            if let Some(mut old) = child.take() {
                let _ = old.kill();
                let _ = old.wait();
            }
            stdin = None;
            cur_dims = (frame.w, frame.h);
            match spawn_ffmpeg(frame.w, frame.h, fps, bitrate, preset) {
                Some(mut c) => {
                    if let Some(out) = c.stdout.take() {
                        let tx2 = au_tx.clone();
                        std::thread::spawn(move || encoder_reader(out, tx2));
                    }
                    stdin = c.stdin.take();
                    child = Some(c);
                }
                None => {
                    eprintln!("[linux-play] encoder: gagal spawn ffmpeg");
                    return;
                }
            }
        }
        if let Some(stdin) = stdin.as_mut() {
            if stdin.write_all(&frame.data).is_err() {
                break;
            }
        }
    }
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
}
