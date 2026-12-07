import { For, Show, createMemo, createSignal, onSettled } from "solid-js";
import {
  Session,
  hello,
  normalizeBase,
  saveSession,
} from "../api";
import { Icon } from "../components/Icon";
import { playSfx } from "../sfx";

type Status = { kind: "info" | "err"; msg: string } | null;

export function Connect(props: {
  initial: Session;
  onPaired: (s: Session) => void;
}) {
  const [base, setBase] = createSignal(props.initial.base.replace(/^https?:\/\//, ""));
  const [code, setCode] = createSignal(props.initial.code);
  const [status, setStatus] = createSignal<Status>(null);
  const [busy, setBusy] = createSignal(false);
  const [waiting, setWaiting] = createSignal(false);
  const [pairModal, setPairModal] = createSignal(false);
  let pollTimer: number | undefined;

  const session = createMemo<Session>(() => ({
    base: normalizeBase(base()),
    code: code().trim(),
  }));

  const hostLabel = createMemo(() => {
    const b = session().base;
    if (!b) return "masukkan alamat host";
    return b.replace(/^https?:\/\//, "");
  });

  function stopPolling() {
    if (pollTimer !== undefined) {
      clearInterval(pollTimer);
      pollTimer = undefined;
    }
    setWaiting(false);
  }
  onSettled(() => () => stopPolling());

  function startPolling(s: Session) {
    stopPolling();
    setWaiting(true);
    setStatus({ kind: "info", msg: "Menunggu host menekan Pair…" });
    pollTimer = window.setInterval(async () => {
      try {
        const r = await hello(s);
        if (r.paired) {
          stopPolling();
          playSfx("notify", 0.55);
          setPairModal(true);
        }
      } catch {
        /* host belum merespons — terus polling */
      }
    }, 1800);
  }

  async function connect(s: Session, announce = true) {
    if (!s.base) {
      setStatus({ kind: "err", msg: "Alamat host kosong. Isi IP dan port host." });
      return;
    }
    if (s.code.length < 4) {
      setStatus({ kind: "err", msg: "Pairing code belum lengkap." });
      return;
    }
    setBusy(true);
    setStatus(null);
    try {
      const r = await hello(s);
      saveSession(s);
      if (r.paired) {
        if (announce) playSfx("notify", 0.55);
        props.onPaired(s);
      } else {
        startPolling(s);
      }
    } catch (e) {
      setStatus({
        kind: "err",
        msg: e instanceof Error ? e.message : "Tidak bisa terhubung ke host.",
      });
      playSfx("back", 0.4);
    } finally {
      setBusy(false);
    }
  }

  const digits = createMemo(() => code().split(""));
  const boxes = createMemo(() => Array.from({ length: 6 }, (_, i) => digits()[i] ?? ""));

  return (
    <div class="screen">
      <div class="connect-bg" />

      <div class="pbody">
        <div class="phead">
          <div class="mark">
            <div class="lp">LP</div>
            <b>Linux Play</b>
          </div>
          <button class="iconbtn" aria-label="Settings" onClick={() => playSfx("back", 0.35)}>
            <Icon name="settings" />
          </button>
        </div>

        <div class="title">
          Connect to
          <br />
          your host
        </div>
        <div class="lead">Same Wi-Fi, no account. Your phone becomes the controller.</div>

        <div class="hostfield">
          <label for="host-addr">Alamat host</label>
          <input
            id="host-addr"
            class="textinput"
            type="url"
            inputmode="url"
            autocomplete="off"
            placeholder="192.168.64.24:47654"
            value={base()}
            onInput={(e) => setBase(e.currentTarget.value)}
          />
        </div>

        <div class="hostcard">
          <div class="hostrow">
            <div class="hicon">
              <Icon name="smartphone" />
            </div>
            <div class="who">
              <b>linuxplay-host</b>
              <span>{hostLabel()} · ready</span>
            </div>
            <button
              class="pill"
              disabled={busy() || waiting()}
              onClick={() => {
                playSfx("select", 0.45);
                void connect(session());
              }}
            >
              Connect
            </button>
          </div>
        </div>

        <div class="divider">or pair with a code</div>

        <div class="codewrap">
          <div class="codeboxes">
            <For each={boxes()}>
              {(d, i) => (
                <div class={`codebox ${i() === digits().length ? "focus" : ""}`}>
                  {d}
                  <Show when={i() === digits().length}>
                    <i class="caret" />
                  </Show>
                </div>
              )}
            </For>
          </div>
          <input
            class="codeinput"
            type="text"
            inputmode="numeric"
            autocomplete="one-time-code"
            aria-label="Pairing code"
            maxlength={6}
            value={code()}
            onInput={(e) => setCode(e.currentTarget.value.replace(/\D/g, "").slice(0, 6))}
          />
        </div>

        <button
          class="bigbtn"
          disabled={busy() || waiting()}
          onClick={() => {
            playSfx("select", 0.45);
            void connect(session());
          }}
        >
          {waiting() ? "Waiting for host…" : "Pair"}
        </button>

        <Show when={status()}>
          {(s) => (
            <div class={`connstatus ${s().kind === "err" ? "err" : ""}`} role="status">
              <Show when={s().kind === "info"}>
                <Icon name="refresh-cw" class="spin" />
              </Show>
              <span>{s().msg}</span>
            </div>
          )}
        </Show>

        <div class="footnote">
          Find the code on the host: Host → Pairing code. It changes every restart.
        </div>
      </div>

      <Show when={pairModal()}>
        <div
          class="modal"
          onClick={(e) => {
            if (e.target === e.currentTarget) setPairModal(false);
          }}
        >
          <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="pairTitle">
            <div class="ic">
              <Icon name="smartphone" />
            </div>
            <h3 id="pairTitle">Pair request</h3>
            <p>
              <b>linuxplay-host</b> wants to stream to this phone and send input back.
            </p>
            <div class="kv">
              <span>host</span>
              <b>{hostLabel()}</b>
            </div>
            <div class="kv">
              <span>code</span>
              <b>
                {session().code.slice(0, 3)} {session().code.slice(3)}
              </b>
            </div>
            <div class="acts">
              <button
                class="deny"
                onClick={() => {
                  setPairModal(false);
                  setStatus({ kind: "info", msg: "Pairing ditolak. Tekan Pair untuk mencoba lagi." });
                  playSfx("back", 0.4);
                }}
              >
                Decline
              </button>
              <button
                class="allow"
                onClick={() => {
                  setPairModal(false);
                  playSfx("notify", 0.55);
                  props.onPaired(session());
                }}
              >
                Allow
              </button>
            </div>
          </div>
        </div>
      </Show>
    </div>
  );
}
