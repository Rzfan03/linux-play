import { Match, Show, Switch, createSignal, onSettled, untrack } from "solid-js";
import {
  GameDto,
  Session,
  applyDisplayHz,
  clearSession,
  fetchGames,
  launchGame,
  loadSession,
  stopGame,
} from "./api";
import { Icon } from "./components/Icon";
import { Connect } from "./pages/Connect";
import { Detail } from "./pages/Detail";
import { GameScreen } from "./pages/GameScreen";
import { LaunchOverlay } from "./pages/LaunchOverlay";
import { Library } from "./pages/Library";
import { Settings } from "./pages/Settings";
import { playSfx } from "./sfx";

type Screen = "connect" | "library" | "detail" | "game" | "settings";

function BottomNav(props: {
  active: "library" | "settings";
  onLibrary: () => void;
  onController: () => void;
  onSettings: () => void;
}) {
  return (
    <nav class="nav" aria-label="Main">
      <button
        class={props.active === "library" ? "on" : ""}
        aria-current={props.active === "library" ? "page" : undefined}
        onClick={() => {
          playSfx("back", 0.35);
          props.onLibrary();
        }}
      >
        <Icon name="folder" />
        Library
      </button>
      <button
        onClick={() => {
          playSfx("select", 0.4);
          props.onController();
        }}
      >
        <Icon name="gamepad-2" />
        Controller
      </button>
      <button
        class={props.active === "settings" ? "on" : ""}
        aria-current={props.active === "settings" ? "page" : undefined}
        onClick={() => {
          playSfx("back", 0.35);
          props.onSettings();
        }}
      >
        <Icon name="settings" />
        Settings
      </button>
    </nav>
  );
}

export default function App() {
  const [screen, setScreen] = createSignal<Screen>("connect");
  const [session, setSession] = createSignal<Session>(loadSession());
  const [games, setGames] = createSignal<GameDto[]>([]);
  const [selected, setSelected] = createSignal<GameDto | null>(null);
  const [launching, setLaunching] = createSignal(false);
  const [editing, setEditing] = createSignal(false);
  const [toast, setToast] = createSignal<string | null>(null);
  let toastTimer: number | undefined;

  onSettled(() => () => {
    if (toastTimer) clearTimeout(toastTimer);
  });

  // Terapkan refresh rate tersimpan ke native Android (unlock 60/90/120/Auto).
  // Komponen Solid berjalan sekali saat dibuat.
  applyDisplayHz();

  function showToast(msg: string) {
    setToast(msg);
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => setToast(null), 2600);
  }

  async function refreshGames(s: Session): Promise<boolean> {
    try {
      setGames(await fetchGames(s));
      return true;
    } catch (e) {
      showToast(e instanceof Error ? e.message : "Gagal memuat library");
      return false;
    }
  }

  async function enterLibrary(s: Session) {
    setSession(s);
    const ok = await refreshGames(s);
    if (ok) setScreen("library");
    else setScreen("connect");
  }

  function openControllerEdit() {
    setEditing(true);
    setScreen("game");
  }

  async function startPlay(g: GameDto) {
    setSelected(g);
    setLaunching(true);
    setEditing(false);
    try {
      await launchGame(session(), g.id);
    } catch (e) {
      showToast(e instanceof Error ? e.message : "Gagal meluncurkan game");
    }
  }

  function lockLandscape() {
    try {
      void document.documentElement.requestFullscreen?.().catch(() => {});
      const o = (window.screen.orientation ?? null) as unknown as {
        lock?: (o: string) => Promise<void>;
      } | null;
      void o?.lock?.("landscape").catch(() => {});
    } catch {
      /* tidak didukung — abaikan */
    }
  }

  const nav = () => (
    <BottomNav
      active={screen() === "settings" ? "settings" : "library"}
      onLibrary={() => setScreen("library")}
      onController={openControllerEdit}
      onSettings={() => setScreen("settings")}
    />
  );

  return (
    <div style={{ position: "relative", height: "100%" }}>
      <Switch>
        <Match when={screen() === "connect"}>
          <Connect
            initial={untrack(() => session())}
            onPaired={(s) => {
              void enterLibrary(s);
            }}
          />
        </Match>

        <Match when={screen() === "library"}>
          <Library
            session={untrack(() => session())}
            games={games()}
            onOpen={(g) => {
              setSelected(g);
              setScreen("detail");
            }}
            onRefresh={() => void refreshGames(session())}
          />
          {nav()}
        </Match>

        <Match when={screen() === "detail" && selected()}>
          {(g) => (
            <>
              <Detail
                session={untrack(() => session())}
                game={g()}
                onBack={() => setScreen("library")}
                onPlay={(game) => void startPlay(game)}
                onEditController={openControllerEdit}
              />
              {nav()}
              <Show when={launching()}>
                <LaunchOverlay
                  session={untrack(() => session())}
                  game={g()}
                  onDone={() => {
                    setLaunching(false);
                    setScreen("game");
                    lockLandscape();
                  }}
                  onCancel={() => {
                    setLaunching(false);
                    playSfx("back", 0.4);
                    void stopGame(session());
                    showToast("Peluncuran dibatalkan");
                  }}
                />
              </Show>
            </>
          )}
        </Match>

        <Match when={screen() === "game"}>
          <GameScreen
            session={untrack(() => session())}
            game={selected() ?? games()[0] ?? null}
            editing={editing()}
            onExit={() => {
              setEditing(false);
              void stopGame(session());
              setScreen(selected() ? "detail" : "library");
            }}
            onToast={showToast}
          />
        </Match>

        <Match when={screen() === "settings"}>
          <Settings
            session={untrack(() => session())}
            onDisconnect={() => {
              clearSession();
              setGames([]);
              setSelected(null);
              setScreen("connect");
            }}
            onEditController={openControllerEdit}
            onToast={showToast}
          />
          {nav()}
        </Match>
      </Switch>

      <Show when={toast()}>
        <div class="toast" role="status">
          <Icon name="check" />
          <span>{toast()}</span>
        </div>
      </Show>
    </div>
  );
}
