import { Show } from "solid-js";
import { GameDto, Session } from "../api";
import { useArtBlob } from "../art";
import { Icon } from "../components/Icon";
import { playSfx } from "../sfx";

export function Detail(props: {
  session: Session;
  game: GameDto;
  onBack: () => void;
  onPlay: (g: GameDto) => void;
  onEditController: () => void;
}) {
  const art = useArtBlob(props.session, () => props.game.art_capsule ?? props.game.art_portrait);
  return (
    <div class="screen">
      <div class="detail-hero">
        <div class="hero-move drifting">
          <Show when={art()}>{(u) => <img src={u()} alt="" />}</Show>
        </div>
      </div>

      <div class="detail">
        <div class="top">
          <button
            class="iconbtn"
            aria-label="Back"
            onClick={() => {
              playSfx("back", 0.4);
              props.onBack();
            }}
          >
            <Icon name="arrow-left" />
          </button>
          <button
            class="iconbtn"
            aria-label="Game settings"
            onClick={() => playSfx("select", 0.4)}
          >
            <Icon name="settings" />
          </button>
        </div>

        <div class="body">
          <h1>{props.game.title}</h1>
          <div class="meta">
            <span>{props.game.steam_appid ? `Steam ${props.game.steam_appid}` : "Installed"}</span>
            <i />
            <span>installed</span>
            <i />
            <span>1920×1080 · 60 fps</span>
          </div>

          <button
            class="bigbtn"
            style={{ "margin-top": "18px", "margin-bottom": "0" }}
            onClick={() => props.onPlay(props.game)}
          >
            <Icon name="play" />
            Play on host
          </button>

          <div class="rows">
            <button
              class="r"
              onClick={() => {
                playSfx("select", 0.4);
                props.onEditController();
              }}
            >
              <Icon name="gamepad-2" />
              <span>Controller</span>
              <span class="v">Per game</span>
              <Icon name="chevron-right" class="chev" />
            </button>
            <button class="r" onClick={() => playSfx("select", 0.4)}>
              <Icon name="sliders-horizontal" />
              <span>Runner</span>
              <span class="v">System</span>
              <Icon name="chevron-right" class="chev" />
            </button>
            <div class="r">
              <Icon name="wifi" />
              <span>Stream</span>
              <span class="livev">
                <span class="led" />
                H.264 · 20 Mbps
              </span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
