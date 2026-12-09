import { For, createSignal } from "solid-js";
import {
  DisplayHz,
  Session,
  applyDisplayHz,
  clearSession,
  displayHz,
  normalizeBase,
  saveSession,
} from "../api";
import { Icon } from "../components/Icon";
import { playSfx } from "../sfx";

export function Settings(props: {
  session: Session;
  onDisconnect: () => void;
  onEditController: () => void;
  onToast: (msg: string) => void;
}) {
  const [base, setBase] = createSignal(props.session.base.replace(/^https?:\/\//, ""));
  const [code, setCode] = createSignal(props.session.code);
  const [hz, setHz] = createSignal<DisplayHz>(displayHz());

  const HZ_OPTIONS: { value: DisplayHz; label: string; note: string }[] = [
    { value: 0, label: "Auto", note: "tertinggi" },
    { value: 60, label: "60 Hz", note: "hemat" },
    { value: 90, label: "90 Hz", note: "" },
    { value: 120, label: "120 Hz", note: "" },
  ];

  function pickHz(v: DisplayHz, label: string) {
    setHz(v);
    applyDisplayHz(v);
    playSfx("notify", 0.5);
    props.onToast(
      v === 0
        ? "Refresh rate Auto — tertinggi sesuai layar HP"
        : `Refresh rate ${label} (sesuai dukungan layar)`,
    );
  }

  function save() {
    const s: Session = { base: normalizeBase(base()), code: code().trim() };
    if (!s.base || s.code.length < 4) {
      props.onToast("Alamat host dan pairing code wajib diisi");
      playSfx("back", 0.4);
      return;
    }
    saveSession(s);
    playSfx("notify", 0.55);
    props.onToast("Tersimpan");
  }

  return (
    <div class="screen">
      <div class="setwrap">
        <div class="phead">
          <div class="mark">
            <div class="lp">LP</div>
            <b>Linux Play</b>
          </div>
        </div>
        <h1>Settings</h1>
        <div class="sub">Host yang terhubung dan tampilan controller.</div>

        <div class="hostfield" style={{ "margin-top": "8px" }}>
          <label for="set-host">Alamat host</label>
          <input
            id="set-host"
            class="textinput"
            type="url"
            inputmode="url"
            placeholder="192.168.64.24:47654"
            value={base()}
            onInput={(e) => setBase(e.currentTarget.value)}
          />
        </div>
        <div class="hostfield" style={{ "margin-top": "14px" }}>
          <label for="set-code">Pairing code</label>
          <input
            id="set-code"
            class="textinput"
            type="text"
            inputmode="numeric"
            maxlength={6}
            placeholder="6 digit dari host"
            value={code()}
            onInput={(e) => setCode(e.currentTarget.value.replace(/\D/g, "").slice(0, 6))}
          />
        </div>
        <button class="bigbtn" onClick={save}>
          Simpan
        </button>

        <div class="setgroup">
          <div class="gh">Display · refresh rate</div>
          <For each={HZ_OPTIONS}>
            {(opt) => (
              <button
                class="setrow"
                aria-pressed={hz() === opt.value ? "true" : "false"}
                onClick={() => pickHz(opt.value, opt.label)}
              >
                <Icon name="maximize-2" />
                <span>{opt.label}</span>
                <span class="v">
                  {hz() === opt.value ? "Aktif" : opt.note}
                </span>
                {hz() === opt.value ? <Icon name="check" /> : null}
              </button>
            )}
          </For>
        </div>

        <div class="setgroup">
          <div class="gh">Controller</div>
          <button
            class="setrow"
            onClick={() => {
              playSfx("select", 0.4);
              props.onEditController();
            }}
          >
            <Icon name="gamepad-2" />
            <span>Edit layout</span>
            <span class="v">Per game</span>
          </button>
        </div>

        <div class="setgroup">
          <div class="gh">Sesi</div>
          <button
            class="setrow danger"
            onClick={() => {
              clearSession();
              playSfx("back", 0.45);
              props.onDisconnect();
            }}
          >
            <Icon name="x" />
            <span>Putuskan dari host</span>
          </button>
        </div>

        <div class="footnote" style={{ "margin-top": "22px" }}>
          Linux Play client 0.1.0 · streaming WebRTC dari host Rust.
        </div>
      </div>
    </div>
  );
}
