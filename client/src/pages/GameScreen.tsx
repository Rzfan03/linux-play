import {
  For,
  Show,
  createSignal,
  createStore,
  onSettled,
} from "solid-js";
import { GameDto, Session, loadLayout, saveLayout } from "../api";
import { useArtBlob } from "../art";
import { Icon } from "../components/Icon";
import { playSfx } from "../sfx";

// Ruang desain controller 844×390 (landscape phone), diskalakan ke layar.
const DW = 844;
const DH = 390;

type Kind = "shoulder" | "dpad" | "stick" | "face" | "mini" | "extra";
type Mode = "gamepad" | "pc";

interface CtlItem {
  id: string;
  kind: Kind;
  label: string;
  bind: string;
  x: number;
  y: number;
  scale: number;
  opacity: number;
  kx: number;
  ky: number;
}

const SIZE: Record<Kind, [number, number]> = {
  shoulder: [46, 28],
  dpad: [126, 126],
  stick: [82, 82],
  face: [46, 46],
  mini: [30, 30],
  extra: [46, 46],
};

function bindShort(bind: string): string {
  if (bind.startsWith("pad:")) return bind.slice(4);
  if (bind.startsWith("mouse:"))
    return bind.slice(6) === "left" ? "LMB" : bind.slice(6) === "right" ? "RMB" : "MMB";
  if (bind.startsWith("wheel:")) return bind.slice(6) === "up" ? "WhU" : "WhD";
  if (bind.startsWith("key:")) {
    const c = bind.slice(4);
    if (c.startsWith("Key") && c.length === 4) return c.slice(3);
    if (c.startsWith("Digit")) return c.slice(5);
    return c
      .replace("ShiftLeft", "Shift")
      .replace("ShiftRight", "Shift")
      .replace("ControlLeft", "Ctrl")
      .replace("ControlRight", "Ctrl")
      .replace("AltLeft", "Alt")
      .replace("AltRight", "Alt")
      .replace("ArrowUp", "Up")
      .replace("ArrowDown", "Down")
      .replace("ArrowLeft", "Left")
      .replace("ArrowRight", "Right");
  }
  return "?";
}

function defaultBind(id: string, label: string): string {
  switch (id) {
    case "lt": return "pad:LT";
    case "lb": return "pad:LB";
    case "rt": return "pad:RT";
    case "rb": return "pad:RB";
    case "stickL": return "pad:L3";
    case "stickR": return "pad:R3";
    case "menu": return "pad:Start";
    case "home": return "pad:Back";
    case "faceA": return "pad:A";
    case "faceB": return "pad:B";
    case "faceX": return "pad:X";
    case "faceY": return "pad:Y";
    default:
      return /^[A-Z]$/.test(label) ? `key:Key${label}` : "none";
  }
}

function mkItem(
  id: string,
  kind: Kind,
  label: string,
  x: number,
  y: number,
  bind?: string,
): CtlItem {
  return {
    id,
    kind,
    label,
    bind: bind ?? defaultBind(id, label),
    x,
    y,
    scale: 1,
    opacity: 1,
    kx: 0,
    ky: 0,
  };
}

/** Layout gamepad standar: ABXY adalah 4 tombol terpisah, masing-masing
 *  bisa dipindah dan di-rebind sendiri-sendiri. */
function defaultGamepadLayout(): CtlItem[] {
  const ox = DW - 28 - 150;
  const oy = 132;
  return [
    mkItem("lt", "shoulder", "LT", 28, 52),
    mkItem("lb", "shoulder", "LB", 90, 52),
    mkItem("rt", "shoulder", "RT", DW - 28 - 46, 52),
    mkItem("rb", "shoulder", "RB", DW - 90 - 46, 52),
    mkItem("dpad", "dpad", "D-Pad", 28, 150, "pad:Up"),
    mkItem("stickL", "stick", "L3", 172, 254),
    mkItem("stickR", "stick", "R3", DW - 190 - 82, 254),
    mkItem("faceY", "face", "Y", ox + 52, oy),
    mkItem("faceX", "face", "X", ox, oy + 52),
    mkItem("faceB", "face", "B", ox + 104, oy + 52),
    mkItem("faceA", "face", "A", ox + 52, oy + 104),
    mkItem("menu", "mini", "Menu", 372, DH - 14 - 30),
    mkItem("home", "mini", "Home", 412, DH - 14 - 30),
  ];
}

/** Layout PC: WASD + mouse + tombol keyboard yang umum dipakai game PC. */
function defaultPcLayout(): CtlItem[] {
  return [
    mkItem("wKey", "face", "W", 150, 140, "key:KeyW"),
    mkItem("aKey", "face", "A", 98, 192, "key:KeyA"),
    mkItem("sKey", "face", "S", 150, 244, "key:KeyS"),
    mkItem("dKey", "face", "D", 202, 192, "key:KeyD"),
    mkItem("mmb", "face", "MMB", 640, 150, "mouse:middle"),
    mkItem("lmb", "face", "LMB", 588, 202, "mouse:left"),
    mkItem("rmb", "face", "RMB", 692, 202, "mouse:right"),
    mkItem("escKey", "face", "Esc", 44, 316, "key:Escape"),
    mkItem("tabKey", "face", "Tab", 100, 316, "key:Tab"),
    mkItem("shiftKey", "face", "Shift", 160, 316, "key:ShiftLeft"),
    mkItem("spaceKey", "face", "Space", 230, 316, "key:Space"),
    mkItem("ctrlKey", "face", "Ctrl", 292, 316, "key:ControlLeft"),
    mkItem("altKey", "face", "Alt", 350, 316, "key:AltLeft"),
    mkItem("enterKey", "face", "Enter", 640, 316, "key:Enter"),
    mkItem("upKey", "face", "Up", 540, 316, "key:ArrowUp"),
    mkItem("downKey", "face", "Down", 440, 316, "key:ArrowDown"),
    mkItem("menu", "mini", "Menu", 372, DH - 14 - 30, "key:Escape"),
    mkItem("home", "mini", "Home", 412, DH - 14 - 30, "key:Enter"),
  ];
}

interface SavedLayoutV2 {
  mode: Mode;
  showLabels: boolean;
  gamepad: CtlItem[];
  pc: CtlItem[];
}

function normalizeItems(items: CtlItem[], defaults: CtlItem[]): CtlItem[] {
  const byId = new Map(items.map((i) => [i.id, i]));
  const merged = defaults.map((d) => {
    const saved = byId.get(d.id);
    return saved ? { ...d, ...saved, bind: saved.bind ?? d.bind } : d;
  });
  for (const it of items) {
    if (
      (it.kind === "extra" || it.kind === "face") &&
      !merged.some((d) => d.id === it.id)
    ) {
      merged.push({ ...it, bind: it.bind ?? "none" });
    }
  }
  return merged;
}

function migrateV1(): SavedLayoutV2 {
  try {
    const raw = localStorage.getItem("linuxplay.layout.v1");
    if (raw) {
      const v1 = JSON.parse(raw) as { items: CtlItem[]; showLabels?: boolean };
      const old = v1.items ?? [];
      const abxy = old.find((i) => i.id === "abxy");
      const converted: CtlItem[] = [];
      for (const it of old) {
        if (it.id === "abxy") {
          converted.push(
            mkItem("faceY", "face", "Y", it.x + 52, it.y),
            mkItem("faceX", "face", "X", it.x, it.y + 52),
            mkItem("faceB", "face", "B", it.x + 104, it.y + 52),
            mkItem("faceA", "face", "A", it.x + 52, it.y + 104),
          );
        } else {
          converted.push(it);
        }
      }
      void abxy;
      return {
        mode: "gamepad",
        showLabels: v1.showLabels ?? true,
        gamepad: normalizeItems(converted, defaultGamepadLayout()),
        pc: defaultPcLayout(),
      };
    }
  } catch {
    /* abaikan */
  }
  return {
    mode: "gamepad",
    showLabels: true,
    gamepad: defaultGamepadLayout(),
    pc: defaultPcLayout(),
  };
}

function normalizeSaved(saved: SavedLayoutV2): SavedLayoutV2 {
  return {
    mode: saved.mode === "pc" ? "pc" : "gamepad",
    showLabels: saved.showLabels ?? true,
    gamepad: normalizeItems(saved.gamepad, defaultGamepadLayout()),
    pc: normalizeItems(saved.pc, defaultPcLayout()),
  };
}

function isSaved(v: SavedLayoutV2 | null): v is SavedLayoutV2 {
  return !!v && Array.isArray(v.gamepad) && Array.isArray(v.pc);
}

/** Layout per-game (HP). Game yang belum punya layout sendiri mewarisi
 *  layout global lama sebagai seed, lalu tersimpan per-game saat diedit. */
function initialLayout(gameId: string | null): SavedLayoutV2 {
  const perGame = gameId ? loadLayout<SavedLayoutV2 | null>(null, gameId) : null;
  if (isSaved(perGame)) return normalizeSaved(perGame);
  const global = loadLayout<SavedLayoutV2 | null>(null);
  if (isSaved(global)) return normalizeSaved(global);
  return migrateV1();
}

const PAD_BINDS = [
  "pad:A", "pad:B", "pad:X", "pad:Y",
  "pad:LB", "pad:RB", "pad:LT", "pad:RT",
  "pad:L3", "pad:R3", "pad:Start", "pad:Back",
  "pad:Up", "pad:Down", "pad:Left", "pad:Right",
];

const PC_BINDS = [
  "key:Space", "key:Enter", "key:Escape", "key:Tab", "key:Backspace",
  "key:ShiftLeft", "key:ShiftRight", "key:ControlLeft", "key:ControlRight",
  "key:AltLeft", "key:AltRight",
  "key:ArrowUp", "key:ArrowDown", "key:ArrowLeft", "key:ArrowRight",
  ...Array.from({ length: 26 }, (_, i) => `key:Key${String.fromCharCode(65 + i)}`),
  ...Array.from({ length: 10 }, (_, i) => `key:Digit${(i + 1) % 10}`),
  ...Array.from({ length: 12 }, (_, i) => `key:F${i + 1}`),
  "mouse:left", "mouse:right", "mouse:middle", "wheel:up", "wheel:down",
];

function Slider(props: {
  label: string;
  value: number; // 0..100
  display: string;
  onChange: (v: number) => void;
}) {
  let trackEl: HTMLDivElement | undefined;
  const fromEvent = (e: PointerEvent) => {
    const r = trackEl!.getBoundingClientRect();
    const v = Math.round(Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) * 100);
    props.onChange(v);
  };
  return (
    <div class="prow">
      <label>
        {props.label} <b>{props.display}</b>
      </label>
      <div
        class="track"
        ref={trackEl}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          fromEvent(e);
        }}
        onPointerMove={(e) => {
          if (e.buttons & 1) fromEvent(e);
        }}
      >
        <i style={{ width: `${props.value}%` }} />
        <u style={{ left: `${props.value}%` }} />
      </div>
    </div>
  );
}

export function GameScreen(props: {
  session: Session;
  game: GameDto | null;
  editing?: boolean;
  onExit: () => void;
  onToast: (msg: string) => void;
}) {
  const init = initialLayout(props.game?.id ?? null);
  const layouts: Record<Mode, CtlItem[]> = {
    gamepad: init.gamepad.map((i) => ({ ...i, kx: 0, ky: 0 })),
    pc: init.pc.map((i) => ({ ...i, kx: 0, ky: 0 })),
  };
  const [mode, setModeSignal] = createSignal<Mode>(init.mode);
  const [bindPicker, setBindPicker] = createSignal(false);
  const [addMenu, setAddMenu] = createSignal(false);
  const [items, setItems] = createStore<CtlItem[]>(layouts[init.mode]);
  const [showLabels, setShowLabels] = createSignal(init.showLabels);
  const [editing, setEditing] = createSignal(!!props.editing);
  const [selId, setSelId] = createSignal<string>(
    layouts[init.mode][0]?.id ?? "faceA",
  );
  const [pressedId, setPressedId] = createSignal<string | null>(null);
  const [stageScale, setStageScale] = createSignal(1);
  const [streamState, setStreamState] = createSignal<
    "idle" | "connecting" | "live" | "error"
  >("idle");
  let pcRef: RTCPeerConnection | null = null;
  let dcRef: RTCDataChannel | null = null;
  let dpadCode: string | null = null;
  let touchActive = false;
  let stageEl: HTMLDivElement | undefined;
  let videoEl: HTMLVideoElement | undefined;
  let savedSnapshot = JSON.stringify({
    mode: init.mode,
    showLabels: init.showLabels,
    gamepad: layouts.gamepad,
    pc: layouts.pc,
  });

  function persistLayout() {
    layouts[mode()] = items.map((i) => ({ ...i, kx: 0, ky: 0 }));
    const payload: SavedLayoutV2 = {
      mode: mode(),
      showLabels: showLabels(),
      gamepad: layouts.gamepad,
      pc: layouts.pc,
    };
    saveLayout(payload, props.game?.id ?? null);
    savedSnapshot = JSON.stringify(payload);
  }

  function setMode(m: Mode) {
    if (m === mode()) return;
    layouts[mode()] = items.map((i) => ({ ...i, kx: 0, ky: 0 }));
    setModeSignal(m);
    setItems(() => layouts[m].map((i) => ({ ...i, kx: 0, ky: 0 })));
    setSelId(layouts[m][0]?.id ?? selId());
    setBindPicker(false);
    setAddMenu(false);
    persistLayout();
    playSfx("select", 0.45);
  }

  function sendBind(bind: string, down: boolean) {
    if (bind.startsWith("pad:")) {
      sendInput({ t: "pad", btn: bind.slice(4), down });
    } else if (bind.startsWith("key:")) {
      sendInput({ t: "key", code: bind.slice(4), down });
    } else if (bind.startsWith("mouse:")) {
      sendInput({ t: "click", btn: bind.slice(6), down });
    } else if (bind.startsWith("wheel:")) {
      if (down) sendInput({ t: "wheel", dy: bind === "wheel:up" ? -1 : 1 });
    }
  }

  const selected = () => items.find((i) => i.id === selId()) ?? items[0];

  function patchItem(id: string, patch: Partial<CtlItem>) {
    setItems((s) => {
      const it = s.find((i) => i.id === id);
      if (it) Object.assign(it, patch);
    });
  }

  onSettled(() => {
    const ro = new ResizeObserver(() => {
      if (!stageEl) return;
      const r = stageEl.getBoundingClientRect();
      setStageScale(Math.min(r.width / DW, r.height / DH) || 1);
    });
    if (stageEl) ro.observe(stageEl);
    if (props.game) void tryStream();
    return () => {
      ro.disconnect();
      try {
        dcRef?.close();
        pcRef?.close();
      } catch {
        /* abaikan */
      }
    };
  });

  function sendInput(obj: Record<string, unknown>) {
    try {
      if (dcRef && dcRef.readyState === "open") dcRef.send(JSON.stringify(obj));
    } catch {
      /* abaikan */
    }
  }

  async function tryStream() {
    if (!props.game) return;
    setStreamState("connecting");
    try {
      const pc = new RTCPeerConnection({ iceServers: [] });
      pcRef = pc;
      pc.addTransceiver("video", { direction: "recvonly" });
      dcRef = pc.createDataChannel("input");
      pc.ontrack = (ev) => {
        try {
          (ev.receiver as unknown as { playoutDelayHint?: number }).playoutDelayHint = 0;
        } catch {
          /* tidak didukung browser ini */
        }
        if (videoEl && ev.streams[0]) videoEl.srcObject = ev.streams[0];
      };
      pc.onconnectionstatechange = () => {
        if (pc.connectionState === "connected") setStreamState("live");
        else if (
          pc.connectionState === "failed" ||
          pc.connectionState === "disconnected"
        )
          setStreamState("error");
      };
      const offer = await pc.createOffer();
      await pc.setLocalDescription(offer);
      const r = await fetch(`${props.session.base}/offer`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "x-pair-code": props.session.code,
        },
        body: JSON.stringify({ type: offer.type, sdp: offer.sdp }),
        signal: AbortSignal.timeout(10000),
      });
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      const answer = (await r.json()) as RTCSessionDescriptionInit;
      await pc.setRemoteDescription(answer);
    } catch {
      setStreamState("error");
      props.onToast("Stream gagal terhubung ke host");
    }
  }

  function press(id: string, item?: CtlItem) {
    const release = () => {
      setPressedId(null);
      if (dpadCode) {
        sendBind(`pad:${dpadCode}`, false);
        dpadCode = null;
      }
      if (item) sendBind(item.bind ?? "none", false);
    };
    return {
      onPointerDown: (e: PointerEvent) => {
        if (editing()) {
          if (item) startDrag(e, item);
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        setPressedId(id);
        try {
          navigator.vibrate?.(6);
        } catch {
          /* abaikan */
        }
        if (id === "dpad") {
          const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
          const dx = e.clientX - (r.left + r.width / 2);
          const dy = e.clientY - (r.top + r.height / 2);
          dpadCode =
            Math.abs(dx) > Math.abs(dy)
              ? dx > 0
                ? "Right"
                : "Left"
              : dy > 0
                ? "Down"
                : "Up";
          sendBind(`pad:${dpadCode}`, true);
        } else if (item) {
          sendBind(item.bind ?? "none", true);
        }
      },
      onPointerUp: release,
      onPointerCancel: release,
      onPointerLeave: release,
    };
  }

  function startDrag(e: PointerEvent, item: CtlItem) {
    if (!editing()) return;
    e.preventDefault();
    setSelId(item.id);
    const startX = e.clientX;
    const startY = e.clientY;
    const origX = item.x;
    const origY = item.y;
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    let moved = false;
    const move = (ev: PointerEvent) => {
      const s = stageScale();
      const [w, h] = SIZE[item.kind];
      const nx = Math.min(DW - w, Math.max(0, origX + (ev.clientX - startX) / s));
      const ny = Math.min(DH - h, Math.max(0, origY + (ev.clientY - startY) / s));
      if (Math.abs(ev.clientX - startX) > 6 || Math.abs(ev.clientY - startY) > 6) {
        moved = true;
      }
      patchItem(item.id, { x: nx, y: ny });
    };
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      // Ketuk tanpa geser = buka dropdown bind tombol ini.
      if (!moved) {
        setAddMenu(false);
        setBindPicker(true);
        playSfx("select", 0.4);
      }
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  }

  function stickKnob(e: PointerEvent, item: CtlItem) {
    if (editing()) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    setPressedId(item.id);
    sendBind(item.bind ?? "none", true);
    let lastKx = 0;
    let lastKy = 0;
    const move = (ev: PointerEvent) => {
      const r = el.getBoundingClientRect();
      const s = stageScale();
      let dx = (ev.clientX - (r.left + r.width / 2)) / s;
      let dy = (ev.clientY - (r.top + r.height / 2)) / s;
      const len = Math.hypot(dx, dy);
      const max = 22;
      if (len > max) {
        dx = (dx / len) * max;
        dy = (dy / len) * max;
      }
      patchItem(item.id, { kx: dx, ky: dy });
      if (mode() === "gamepad") {
        sendInput({ t: "padaxis", id: item.id, x: dx / 22, y: dy / 22 });
      } else {
        sendInput({ t: "rel", dx: (dx - lastKx) * 1.5, dy: (dy - lastKy) * 1.5 });
      }
      lastKx = dx;
      lastKy = dy;
    };
    const up = () => {
      patchItem(item.id, { kx: 0, ky: 0 });
      setPressedId(null);
      sendBind(item.bind ?? "none", false);
      if (mode() === "gamepad")
        sendInput({ t: "padaxis", id: item.id, x: 0, y: 0 });
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  }

  function enterEdit() {
    playSfx("select", 0.45);
    setEditing(true);
  }

  function exitEdit(save: boolean) {
    if (save) {
      persistLayout();
      const clean = layouts[mode()].map((i) => ({ ...i, kx: 0, ky: 0 }));
      setItems(() => clean);
      playSfx("notify", 0.55);
      props.onToast(
        props.game
          ? `Layout controller ${props.game.title} disimpan`
          : "Layout controller disimpan",
      );
    } else {
      const prev = JSON.parse(savedSnapshot) as SavedLayoutV2;
      layouts.gamepad = prev.gamepad;
      layouts.pc = prev.pc;
      setModeSignal(prev.mode);
      setItems(() => layouts[prev.mode].map((i) => ({ ...i, kx: 0, ky: 0 })));
      setShowLabels(prev.showLabels);
      playSfx("back", 0.4);
    }
    setEditing(false);
    setBindPicker(false);
    setAddMenu(false);
  }

  /** Tambah tombol dari menu dropdown Add component. Tombol baru langsung
   *  punya bind awal sesuai kategorinya dan dropdown bind-nya terbuka,
   *  jadi keybind bisa diganti saat itu juga (gamepad / keyboard / mouse). */
  function addComponent(
    cat: "gamepad" | "pc" | "mouse" = mode() === "gamepad" ? "gamepad" : "pc",
  ) {
    setAddMenu(false);
    const id = `added-${Date.now()}`;
    const kind: Kind = cat === "gamepad" ? "face" : "extra";
    const bind =
      cat === "gamepad" ? "pad:A" : cat === "mouse" ? "mouse:left" : "key:Space";
    setItems((s) => {
      s.push({
        id,
        kind,
        label: bindShort(bind),
        bind,
        x: DW / 2 - 23,
        y: DH / 2 - 23,
        scale: 1,
        opacity: 1,
        kx: 0,
        ky: 0,
      });
    });
    setSelId(id);
    setBindPicker(true);
    playSfx("notify", 0.5);
  }

  function removeSelected() {
    const it = selected();
    if (it.kind !== "face" && it.kind !== "extra") return;
    setItems((s) => s.filter((i) => i.id !== it.id));
    setSelId(items[0]?.id ?? selId());
    setBindPicker(false);
    playSfx("back", 0.45);
  }

  function resetLayout() {
    const fresh = mode() === "gamepad" ? defaultGamepadLayout() : defaultPcLayout();
    layouts[mode()] = fresh;
    setItems(() => fresh.map((i) => ({ ...i, kx: 0, ky: 0 })));
    setSelId(fresh[0]?.id ?? selId());
    setBindPicker(false);
    persistLayout();
    playSfx("notify", 0.5);
    props.onToast("Layout direset ke default");
  }

  const bgArt = useArtBlob(props.session, () =>
    props.game ? (props.game.art_capsule ?? props.game.art_portrait) : null,
  );

  function itemStyle(it: CtlItem) {
    const [w, h] = SIZE[it.kind];
    return {
      left: `${it.x}px`,
      top: `${it.y}px`,
      width: `${w}px`,
      height: `${h}px`,
      transform: `scale(${it.scale})`,
      "transform-origin": "center center",
      opacity: String(it.opacity),
      position: "absolute" as const,
    };
  }

  return (
    <div class="screen" ref={stageEl}>
      <div
        class="gamebg"
        onPointerDown={(e) => {
          if (editing() || !props.game) return;
          const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
          sendInput({
            t: "abs",
            x: (e.clientX - rect.left) / rect.width,
            y: (e.clientY - rect.top) / rect.height,
          });
          sendInput({ t: "click", btn: "left", down: true });
          (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
          touchActive = true;
        }}
        onPointerMove={(e) => {
          if (!touchActive || editing()) return;
          const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
          sendInput({
            t: "abs",
            x: (e.clientX - rect.left) / rect.width,
            y: (e.clientY - rect.top) / rect.height,
          });
        }}
        onPointerUp={() => {
          if (!touchActive) return;
          touchActive = false;
          sendInput({ t: "click", btn: "left", down: false });
        }}
        onPointerCancel={() => {
          if (!touchActive) return;
          touchActive = false;
          sendInput({ t: "click", btn: "left", down: false });
        }}
      >
        <div
          class="hero-move drifting"
          style={{
            opacity: streamState() === "live" ? "0" : "1",
            transition: "opacity .4s",
            "background-image": bgArt() ? `url("${bgArt()}")` : undefined,
            "background-size": "cover",
            "background-position": "center 38%",
          }}
        />
        <video
          ref={videoEl}
          autoplay
          playsinline
          muted
          style={{ opacity: streamState() === "live" ? "1" : "0", transition: "opacity .4s" }}
        />
      </div>

      <div class="hud">
        <button
          class="back"
          aria-label={editing() ? "Done editing" : "Back"}
          onClick={() => {
            if (editing()) exitEdit(false);
            else {
              playSfx("back", 0.4);
              props.onExit();
            }
          }}
        >
          <Icon name="arrow-left" />
        </button>
        <b>{editing() ? "Controller layout" : (props.game?.title ?? "Controller layout")}</b>
        <div class="spacer" />
        <div class="chip">
          <span class="led" />
          {editing()
            ? "60 fps · 12 ms"
            : streamState() === "live"
              ? "live · 60 fps"
              : streamState() === "connecting"
                ? "connecting…"
                : streamState() === "error"
                  ? "stream gagal"
                  : "60 fps · 12 ms · 20 Mbps"}
        </div>
        <Show when={!editing()}>
          <div class="mode-seg">
            <button
              class={mode() === "gamepad" ? "on" : ""}
              onClick={() => setMode("gamepad")}
            >
              Pad
            </button>
            <button class={mode() === "pc" ? "on" : ""} onClick={() => setMode("pc")}>
              PC
            </button>
          </div>
          <button class="tool" aria-label="Customize controller" onClick={enterEdit}>
            <Icon name="sliders-horizontal" />
          </button>
        </Show>
        <div class="sys">
          <Icon name="wifi" />
          <Icon name="battery-medium" />
        </div>
      </div>

      <div
        class={`ctl ${editing() ? "editing" : ""}`}
        style={{
          transform: `translate(calc(-50% - ${editing() ? "124px" : "0px"}),-50%) scale(${stageScale()})`,
          left: "50%",
          top: "50%",
          width: `${DW}px`,
          height: `${DH}px`,
          right: "auto",
          bottom: "auto",
        }}
      >
        <For each={items}>
          {(it) => {
            const sel = () => editing() && selId() === it.id;
            const label = () =>
              showLabels() && (it.kind === "extra" || it.kind === "stick") ? it.label : null;
            return (
              <>
                <Show when={sel()}>
                  <div
                    class="selring"
                    style={{
                      left: `${it.x - 6}px`,
                      top: `${it.y - 6}px`,
                      width: `${SIZE[it.kind][0] + 12}px`,
                      height: `${SIZE[it.kind][1] + 12}px`,
                    }}
                  />
                  <div class="handle" style={{ left: `${it.x - 11}px`, top: `${it.y - 11}px` }} />
                  <div class="handle" style={{ left: `${it.x + SIZE[it.kind][0] + 1}px`, top: `${it.y - 11}px` }} />
                  <div class="handle" style={{ left: `${it.x - 11}px`, top: `${it.y + SIZE[it.kind][1] + 1}px` }} />
                  <div class="handle" style={{ left: `${it.x + SIZE[it.kind][0] + 1}px`, top: `${it.y + SIZE[it.kind][1] + 1}px` }} />
                </Show>

                <Show when={it.kind === "shoulder"}>
                  <div
                    data-ctl={it.id}
                    class={`shoulder ${pressedId() === it.id ? "pressed" : ""}`}
                    style={itemStyle(it)}
                    {...press(it.id, it)}
                  >
                    {it.label}
                    <Show when={label()}>{(l) => <span class="ctl-label">{l()}</span>}</Show>
                  </div>
                </Show>

                <Show when={it.kind === "dpad"}>
                  <div
                    data-ctl={it.id}
                    class={`dpad ${pressedId() === it.id ? "pressed" : ""}`}
                    style={itemStyle(it)}
                    {...press(it.id, it)}
                  >
                    <div class="bar v" />
                    <div class="bar h" />
                    <div class="mid" />
                    <i class="up" />
                    <i class="dn" />
                    <i class="lf" />
                    <i class="rg" />
                  </div>
                </Show>

                <Show when={it.kind === "stick"}>
                  <div
                    data-ctl={it.id}
                    class={`stick ${pressedId() === it.id ? "pressed" : ""}`}
                    style={itemStyle(it)}
                    onPointerDown={(e) => (editing() ? startDrag(e, it) : stickKnob(e, it))}
                  >
                    <div
                      style={{
                        position: "absolute",
                        left: "50%",
                        top: "50%",
                        width: "34px",
                        height: "34px",
                        "border-radius": "50%",
                        background: "rgba(255,255,255,.12)",
                        border: "1.5px solid rgba(255,255,255,.48)",
                        transform: `translate(calc(-50% + ${it.kx}px), calc(-50% + ${it.ky}px))`,
                      }}
                    />
                    <Show when={label()}>{(l) => <span class="ctl-label">{l()}</span>}</Show>
                  </div>
                </Show>

                <Show when={it.kind === "face"}>
                  <div
                    data-ctl={it.id}
                    class={`cbtn face-btn ${pressedId() === it.id ? "pressed" : ""} ${sel() ? "sel" : ""}`}
                    style={itemStyle(it)}
                    {...press(it.id, it)}
                  >
                    {it.label}
                    <Show when={label()}>
                      {(l) => <span class="ctl-label">{l()}</span>}
                    </Show>
                  </div>
                </Show>

                <Show when={it.kind === "mini"}>
                  <button
                    data-ctl={it.id}
                    class="mini"
                    style={itemStyle(it)}
                    {...press(it.id, it)}
                  >
                    <Icon name={it.label === "Home" ? "power" : "sliders-horizontal"} />
                  </button>
                </Show>

                <Show when={it.kind === "extra"}>
                  <div
                    data-ctl={it.id}
                    class={`cbtn extra-btn ${pressedId() === it.id ? "pressed" : ""} ${sel() ? "sel" : ""}`}
                    style={itemStyle(it)}
                    {...press(it.id, it)}
                  >
                    {it.label}
                    <Show when={label()}>{(l) => <span class="ctl-label">{l()}</span>}</Show>
                  </div>
                </Show>
              </>
            );
          }}
        </For>
      </div>

      <Show when={editing()}>
        <div class="panel">
          <h4>Controller layout</h4>
          <div class="pnote">
            Drag to move · tap tombol untuk bind
            {props.game ? ` · ${props.game.title}` : ""}
          </div>
          <div class="mode-seg" style={{ "margin-top": "12px" }}>
            <button
              class={mode() === "gamepad" ? "on" : ""}
              onClick={() => setMode("gamepad")}
            >
              Gamepad
            </button>
            <button class={mode() === "pc" ? "on" : ""} onClick={() => setMode("pc")}>
              PC
            </button>
          </div>

          <Slider
            label="Size"
            value={Math.round(selected().scale * 100)}
            display={`${Math.round(selected().scale * 100)}%`}
            onChange={(v) => patchItem(selected().id, { scale: Math.min(150, Math.max(50, v)) / 100 })}
          />
          <Slider
            label="Opacity"
            value={Math.round(selected().opacity * 100)}
            display={`${Math.round(selected().opacity * 100)}%`}
            onChange={(v) => patchItem(selected().id, { opacity: Math.min(100, Math.max(20, v)) / 100 })}
          />

          <div class="prow rowspace">
            <span>Show labels</span>
            <button
              class={`sw ${showLabels() ? "" : "off"}`}
              aria-label="Show labels"
              onClick={() => setShowLabels(!showLabels())}
            />
          </div>

          <div
            class="bind"
            style={{ cursor: "pointer" }}
            role="button"
            aria-label="Pilih bind"
            onClick={() => {
              setBindPicker(!bindPicker());
              playSfx("select", 0.4);
            }}
          >
            {selected().label}
            <span>bind</span>
            {(selected().bind ?? "none") === "none"
              ? "— pilih —"
              : bindShort(selected().bind ?? "none")}
            <Icon name="chevron-down" />
          </div>
          <Show when={bindPicker()}>
            <div class="bindlist">
              {[
                { title: "Gamepad", binds: PAD_BINDS },
                { title: "PC & mouse", binds: PC_BINDS },
              ].map((group) => (
                <>
                  <div class="bindhead">{group.title}</div>
                  {group.binds.map((b) => (
                    <button
                      class={`bindopt ${selected().bind === b ? "on" : ""}`}
                      onClick={() => {
                        const patch: Partial<CtlItem> = { bind: b };
                        if (
                          selected().kind === "extra" ||
                          selected().kind === "face"
                        ) {
                          patch.label = bindShort(b);
                        }
                        patchItem(selected().id, patch);
                        setBindPicker(false);
                        playSfx("select", 0.45);
                      }}
                    >
                      {bindShort(b)}
                      <span>{b}</span>
                    </button>
                  ))}
                </>
              ))}
              <button
                class={`bindopt ${(selected().bind ?? "none") === "none" ? "on" : ""}`}
                onClick={() => {
                  patchItem(selected().id, { bind: "none" });
                  setBindPicker(false);
                  playSfx("back", 0.4);
                }}
              >
                ?
                <span>none</span>
              </button>
            </div>
          </Show>

          <div class="sp" />
          <div class="addwrap">
            <button
              class="add"
              aria-haspopup="menu"
              aria-expanded={addMenu() ? "true" : "false"}
              onClick={() => {
                setAddMenu(!addMenu());
                playSfx("select", 0.4);
              }}
            >
              Add component <Icon name="chevron-down" />
            </button>
            <Show when={addMenu()}>
              <div class="addmenu" role="menu" aria-label="Tambah tombol">
                <button
                  class="bindopt"
                  role="menuitem"
                  onClick={() => addComponent("gamepad")}
                >
                  Gamepad<span>pad:…</span>
                </button>
                <button
                  class="bindopt"
                  role="menuitem"
                  onClick={() => addComponent("pc")}
                >
                  Keyboard<span>key:…</span>
                </button>
                <button
                  class="bindopt"
                  role="menuitem"
                  onClick={() => addComponent("mouse")}
                >
                  Mouse<span>mouse:…</span>
                </button>
              </div>
            </Show>
          </div>
          <Show when={selected().kind === "extra" || selected().kind === "face"}>
            <button class="remove" onClick={removeSelected}>
              Remove component
            </button>
          </Show>
          <button class="add" onClick={resetLayout}>
            Reset layout
          </button>
          <button class="save" onClick={() => exitEdit(true)}>
            Save layout
          </button>
        </div>
      </Show>

      <Show when={!editing()}>
        <div class="rotate-hint">
          <Icon name="refresh-cw" />
          Putar HP untuk layar penuh
        </div>
      </Show>
    </div>
  );
}
