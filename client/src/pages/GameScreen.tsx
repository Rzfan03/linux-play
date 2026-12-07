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

type Kind = "shoulder" | "dpad" | "stick" | "abxy" | "mini" | "extra";

interface CtlItem {
  id: string;
  kind: Kind;
  label: string;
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
  abxy: [150, 150],
  mini: [30, 30],
  extra: [46, 46],
};

const BINDS: Record<string, string> = {
  A: "Space",
  B: "Esc",
  X: "Tab",
  Y: "Shift",
  LT: "Q",
  LB: "E",
  RT: "R",
  RB: "F",
  L3: "L-Ctrl",
  R3: "R-Ctrl",
};

function defaultLayout(): CtlItem[] {
  const mk = (
    id: string,
    kind: Kind,
    label: string,
    x: number,
    y: number,
  ): CtlItem => ({ id, kind, label, x, y, scale: 1, opacity: 1, kx: 0, ky: 0 });
  return [
    mk("lt", "shoulder", "LT", 28, 52),
    mk("lb", "shoulder", "LB", 90, 52),
    mk("rt", "shoulder", "RT", DW - 28 - 46, 52),
    mk("rb", "shoulder", "RB", DW - 90 - 46, 52),
    mk("dpad", "dpad", "D-Pad", 28, 150),
    mk("stickL", "stick", "L3", 172, 254),
    mk("stickR", "stick", "R3", DW - 190 - 82, 254),
    mk("abxy", "abxy", "A", DW - 28 - 150, 132),
    mk("menu", "mini", "Menu", 372, DH - 14 - 30),
    mk("home", "mini", "Home", 412, DH - 14 - 30),
  ];
}

interface SavedLayout {
  items: CtlItem[];
  showLabels: boolean;
}

function initialLayout(): SavedLayout {
  const saved = loadLayout<SavedLayout | null>(null);
  if (saved && Array.isArray(saved.items) && saved.items.length > 0) {
    const byId = new Map(saved.items.map((i) => [i.id, i]));
    const items = defaultLayout().map((d) => ({ ...d, ...(byId.get(d.id) ?? {}) }));
    for (const it of saved.items) {
      if (it.kind === "extra" && !items.some((d) => d.id === it.id)) items.push(it);
    }
    return { items, showLabels: saved.showLabels ?? true };
  }
  return { items: defaultLayout(), showLabels: true };
}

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
  const init = initialLayout();
  const [items, setItems] = createStore<CtlItem[]>(init.items);
  const [showLabels, setShowLabels] = createSignal(init.showLabels);
  const [editing, setEditing] = createSignal(!!props.editing);
  const [selId, setSelId] = createSignal<string>("abxy");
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
  let savedSnapshot = JSON.stringify({ items: init.items, showLabels: init.showLabels });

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

  function keyCodeFor(id: string, label: string): string | null {
    if (id.startsWith("abxy")) {
      const l = id.slice(-1);
      return l === "A"
        ? "Space"
        : l === "B"
          ? "Escape"
          : l === "X"
            ? "Tab"
            : l === "Y"
              ? "ShiftLeft"
              : null;
    }
    switch (id) {
      case "lt":
        return "KeyQ";
      case "lb":
        return "KeyE";
      case "rt":
        return "KeyR";
      case "rb":
        return "KeyF";
      case "menu":
        return "Escape";
      case "home":
        return "MetaLeft";
      default:
        return /^[A-Z]$/.test(label) ? `Key${label}` : null;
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
        sendInput({ t: "key", code: dpadCode, down: false });
        dpadCode = null;
      }
      const code = item ? keyCodeFor(id, item.label) : keyCodeFor(id, "");
      if (code) sendInput({ t: "key", code, down: false });
    };
    return {
      onPointerDown: (e: PointerEvent) => {
        if (editing()) {
          if (item) startDrag(e, item);
          return;
        }
        e.preventDefault();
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
                ? "ArrowRight"
                : "ArrowLeft"
              : dy > 0
                ? "ArrowDown"
                : "ArrowUp";
          sendInput({ t: "key", code: dpadCode, down: true });
        } else {
          const code = item ? keyCodeFor(id, item.label) : keyCodeFor(id, "");
          if (code) sendInput({ t: "key", code, down: true });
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
    const move = (ev: PointerEvent) => {
      const s = stageScale();
      const [w, h] = SIZE[item.kind];
      const nx = Math.min(DW - w, Math.max(0, origX + (ev.clientX - startX) / s));
      const ny = Math.min(DH - h, Math.max(0, origY + (ev.clientY - startY) / s));
      patchItem(item.id, { x: nx, y: ny });
    };
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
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
      sendInput({ t: "rel", dx: (dx - lastKx) * 1.5, dy: (dy - lastKy) * 1.5 });
      lastKx = dx;
      lastKy = dy;
    };
    const up = () => {
      patchItem(item.id, { kx: 0, ky: 0 });
      setPressedId(null);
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
      const clean = items.map((i) => ({ ...i, kx: 0, ky: 0 }));
      const payload: SavedLayout = { items: clean, showLabels: showLabels() };
      saveLayout(payload);
      savedSnapshot = JSON.stringify(payload);
      setItems(() => clean);
      playSfx("notify", 0.55);
      props.onToast("Layout controller disimpan");
    } else {
      const prev = JSON.parse(savedSnapshot) as SavedLayout;
      setItems(() => prev.items);
      setShowLabels(prev.showLabels);
      playSfx("back", 0.4);
    }
    setEditing(false);
  }

  function addComponent() {
    const letters = ["M", "N", "P", "G", "K", "V"];
    const used = new Set(items.map((i) => i.label));
    const label = letters.find((l) => !used.has(l)) ?? "X2";
    const id = `extra-${Date.now()}`;
    setItems((s) => {
      s.push({ id, kind: "extra", label, x: DW / 2 - 23, y: DH / 2 - 23, scale: 1, opacity: 1, kx: 0, ky: 0 });
    });
    setSelId(id);
    playSfx("notify", 0.5);
  }

  function removeSelected() {
    const it = selected();
    if (it.kind !== "extra") return;
    setItems((s) => s.filter((i) => i.id !== it.id));
    setSelId("abxy");
    playSfx("back", 0.45);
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

                <Show when={it.kind === "abxy"}>
                  <div
                    data-ctl={it.id}
                    class="abxy"
                    style={itemStyle(it)}
                    onPointerDown={(e) => (editing() ? startDrag(e, it) : undefined)}
                  >
                    <For each={["Y", "X", "B", "A"]}>
                      {(b) => (
                        <div
                          class={`cbtn ${b.toLowerCase()} ${pressedId() === it.id + b ? "pressed" : ""} ${sel() && b === "A" ? "sel" : ""}`}
                          style={{ "pointer-events": editing() ? "none" : "auto" }}
                          {...press(it.id + b)}
                        >
                          {b}
                        </div>
                      )}
                    </For>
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
          <div class="pnote">Drag to move · pinch to resize</div>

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

          <div class="bind">
            {selected().label}
            <span>bind</span>
            {BINDS[selected().label] ?? "—"}
          </div>

          <div class="sp" />
          <button class="add" onClick={addComponent}>
            Add component
          </button>
          <Show when={selected().kind === "extra"}>
            <button class="remove" onClick={removeSelected}>
              Remove component
            </button>
          </Show>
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
