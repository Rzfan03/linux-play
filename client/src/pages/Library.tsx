import { For, Show, createEffect, createSignal, onSettled } from "solid-js";
import { GameDto, Session, ping } from "../api";
import { useArtBlob } from "../art";
import { playSfx } from "../sfx";

export function Library(props: {
  session: Session;
  games: GameDto[];
  onOpen: (g: GameDto) => void;
  onRefresh: () => void;
}) {
  const [sel, setSel] = createSignal(0);
  const [ms, setMs] = createSignal<number | null>(null);
  let carouselEl: HTMLDivElement | undefined;
  const tileRefs: (HTMLButtonElement | undefined)[] = [];

  onSettled(() => {
    void (async () => {
      try {
        setMs(await ping(props.session.base));
      } catch {
        setMs(null);
      }
    })();
  });

  createEffect(
    () => sel(),
    (v) => {
      tileRefs[v]?.scrollIntoView({ behavior: "smooth", inline: "center", block: "nearest" });
    },
  );

  const heroUrls = props.games.map((g) =>
    useArtBlob(props.session, () => g.art_capsule ?? g.art_portrait),
  );
  const portUrls = props.games.map((g) =>
    useArtBlob(props.session, () => g.art_portrait ?? g.art_capsule),
  );

  const current = () => props.games[sel()] as GameDto | undefined;

  function tap(i: number) {
    if (i !== sel()) {
      setSel(i);
      playSfx("scroll", 0.4);
    } else {
      const g = props.games[i];
      if (g) {
        playSfx("start", 0.5);
        props.onOpen(g);
      }
    }
  }

  return (
    <div class="screen">
      <div class="libhero">
        <For each={props.games}>
          {(g, i) => (
            <div
              class={`hero-layer ${i() === sel() ? "on" : ""}`}
              style={
                heroUrls[i()]()
                  ? { "background-image": `url("${heroUrls[i()]()}")` }
                  : undefined
              }
            />
          )}
        </For>
      </div>

      <div class="libwrap">
        <div class="libhead">
          <div>
            <h1>Library</h1>
            <span class="count">{props.games.length} games</span>
          </div>
          <button
            class="iconbtn"
            aria-label="Refresh library"
            onClick={() => {
              playSfx("select", 0.4);
              props.onRefresh();
            }}
          >
            <img class="i" src={`${import.meta.env.BASE_URL}icons/refresh-cw.svg`} alt="" />
          </button>
        </div>

        <div class="hostline">
          <span class="led" />
          linuxplay-host
          <span class="ms">{ms() !== null ? `${ms()} ms` : "— ms"}</span>
        </div>

        <div class="libgap" />

        <Show
          when={current()}
          fallback={
            <div class="libempty">
              <b>Library kosong</b>
              Tambah game dari host (Library → Add game), lalu refresh.
            </div>
          }
        >
          {(g) => (
            <>
              <div class="libinfo">
                <b>{g().title}</b>
                <span>
                  {g().steam_appid ? `Steam ${g().steam_appid}` : "Installed"} · ketuk lagi
                  untuk membuka
                </span>
              </div>
              <div class="carousel" ref={carouselEl}>
                <For each={props.games}>
                  {(game, i) => {
                    return (
                      <button
                        class={`gtile ${i() === sel() ? "sel" : ""}`}
                        aria-label={game.title}
                        aria-pressed={i() === sel() ? "true" : "false"}
                        ref={(el) => { tileRefs[i()] = el; }}
                        onClick={() => tap(i())}
                        onFocus={() => setSel(i())}
                      >
                        <div class="art">
                          <Show
                            when={portUrls[i()]()}
                            fallback={
                              <div class="art-glyph">{game.title.charAt(0) || "?"}</div>
                            }
                          >
                            {(u) => <img src={u()} alt="" />}
                          </Show>
                        </div>
                      </button>
                    );
                  }}
                </For>
              </div>
            </>
          )}
        </Show>
      </div>
    </div>
  );
}
