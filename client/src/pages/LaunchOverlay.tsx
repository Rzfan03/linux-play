import { Show, createEffect, createSignal } from "solid-js";
import { GameDto, Session, deviceName } from "../api";
import { useArtBlob } from "../art";
import { Icon } from "../components/Icon";

/** Transisi peluncuran ringkas: key art, brand + judul, divider, satu status,
 *  garis progres tipis, "Press any button to cancel". Ketuk = batal. */
export function LaunchOverlay(props: {
  session: Session;
  game: GameDto;
  onDone: () => void;
  onCancel: () => void;
}) {
  const [pct, setPct] = createSignal(0);
  const [ready, setReady] = createSignal(false);
  let raf = 0;
  let doneTimer: number | undefined;
  let cancelled = false;

  createEffect(
    () => 0,
    () => {
    const dur = 3000;
    const t0 = performance.now();
    const step = (now: number) => {
      if (cancelled) return;
      const k = Math.min(1, (now - t0) / dur);
      // Cepat ke 86% lalu merayap — sama seperti splash host.
      const e = k < 0.82 ? (k / 0.82) * 0.86 : 0.86 + ((k - 0.82) / 0.18) * 0.14;
      setPct(e * 100);
      if (k < 1) {
        raf = requestAnimationFrame(step);
      } else {
        setReady(true);
        doneTimer = window.setTimeout(() => {
          if (!cancelled) props.onDone();
        }, 650);
      }
    };
    raf = requestAnimationFrame(step);
    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
      if (doneTimer) clearTimeout(doneTimer);
    };
    },
  );

  const art = useArtBlob(props.session, () => props.game.art_capsule ?? props.game.art_portrait);

  return (
    <div
      class={`launch-overlay ${ready() ? "ready" : ""}`}
      role="dialog"
      aria-label={`Starting ${props.game.title}`}
      onClick={() => {
        cancelled = true;
        props.onCancel();
      }}
    >
      <div class="launch-art">
        <Show when={art()}>{(u) => <img src={u()} alt="" />}</Show>
      </div>
      <div class="launch-dim" />

      <div class="launch-top">
        <span class="lp">LP</span>
        <span>Linux Play</span>
        <span class="st">
          <i />
          {deviceName()}
        </span>
      </div>

      <div class="launch-mid">
        <Show
          when={ready()}
          fallback={
            <>
              <div class="leyebrow">Linux Play</div>
              <div class="ltitle">{props.game.title}</div>
              <div class="ldivider" />
              <div class="lstage">
                <Icon name="refresh-cw" />
                Preparing stream
              </div>
            </>
          }
        >
          <div class="live-end">
            <div class="big">Live</div>
            <div class="small">Streaming to your phone</div>
          </div>
        </Show>
      </div>

      <Show when={!ready()}>
        <div class="launch-cancel">Press any button to cancel</div>
      </Show>
      <div class="launch-prog">
        <i style={{ width: `${pct()}%` }} />
      </div>
    </div>
  );
}
