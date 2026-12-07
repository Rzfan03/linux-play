import { createSignal } from "solid-js";
import { Session, clearSession, normalizeBase, saveSession } from "../api";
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
            <span class="v">Default</span>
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
