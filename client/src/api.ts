/** Klien API host Linux Play (Rust/axum di LAN). */

export interface GameDto {
  id: string;
  title: string;
  path: string;
  steam_appid: number | null;
  art_portrait: string | null;
  art_capsule: string | null;
  art_icon: string | null;
}

export interface Session {
  /** Base URL host, mis. http://192.168.64.24:47654 (tanpa slash akhir). */
  base: string;
  code: string;
}

/** Normalisasi input user menjadi base URL. Terima "192.168.1.2:47654",
 *  "http://192.168.1.2:47654", atau kosong (pakai default port host). */
export function normalizeBase(input: string): string {
  let s = input.trim();
  if (!s) return "";
  if (!/^https?:\/\//i.test(s)) s = `http://${s}`;
  s = s.replace(/\/+$/, "");
  try {
    const u = new URL(s);
    if (!u.port) u.port = "47654";
    return u.toString().replace(/\/$/, "");
  } catch {
    return s;
  }
}

function headers(code: string): HeadersInit {
  return { "Content-Type": "application/json", "x-pair-code": code };
}

export async function ping(base: string): Promise<number> {
  const t0 = performance.now();
  const r = await fetch(`${base}/api/ping`, { signal: AbortSignal.timeout(4000) });
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return Math.round(performance.now() - t0);
}

export async function hello(
  session: Session,
  name?: string,
): Promise<{ ok: boolean; paired: boolean }> {
  const r = await fetch(`${session.base}/api/hello`, {
    method: "POST",
    headers: headers(session.code),
    body: JSON.stringify({ name: name ?? deviceName() }),
    signal: AbortSignal.timeout(5000),
  });
  if (r.status === 401) throw new Error("Kode pairing salah atau server belum berjalan");
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return (await r.json()) as { ok: boolean; paired: boolean };
}

export function deviceName(): string {
  try {
    const ua = navigator.userAgent;
    const m = /Android[^;]*;\s*([^)]+)\)/.exec(ua);
    if (m) return m[1].trim();
  } catch {
    /* abaikan */
  }
  return "Android phone";
}

export async function fetchGames(session: Session): Promise<GameDto[]> {
  const r = await fetch(`${session.base}/api/games`, {
    headers: { "x-pair-code": session.code },
    signal: AbortSignal.timeout(6000),
  });
  if (r.status === 401) throw new Error("Sesi ditolak host. Pairing code mungkin berubah.");
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return (await r.json()) as GameDto[];
}

export async function launchGame(session: Session, gameId: string): Promise<void> {
  const r = await fetch(`${session.base}/api/launch`, {
    method: "POST",
    headers: headers(session.code),
    body: JSON.stringify({ id: gameId }),
    signal: AbortSignal.timeout(6000),
  });
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
}

export async function stopGame(session: Session): Promise<void> {
  try {
    await fetch(`${session.base}/api/stop-game`, {
      method: "POST",
      headers: headers(session.code),
      body: "{}",
      signal: AbortSignal.timeout(4000),
    });
  } catch {
    /* host tak terjangkau — tidak apa-apa */
  }
}

/** URL artwork. <img> tidak bisa kirim header, host menerima ?code=. */
export function artUrl(session: Session, path: string | null): string | null {
  if (!path) return null;
  return `${session.base}${path}?code=${encodeURIComponent(session.code)}`;
}

/** Artwork terbaik untuk backdrop layar penuh. */
export function heroArt(session: Session, g: GameDto): string | null {
  return artUrl(session, g.art_capsule) ?? artUrl(session, g.art_portrait);
}

export function portraitArt(session: Session, g: GameDto): string | null {
  return artUrl(session, g.art_portrait) ?? artUrl(session, g.art_capsule);
}

// ------------------------------------------------------------------ storage

const K_HOST = "linuxplay.host";
const K_CODE = "linuxplay.code";
const K_LAYOUT = "linuxplay.layout.v2";

export function loadSession(): Session {
  try {
    return {
      base: localStorage.getItem(K_HOST) ?? "",
      code: localStorage.getItem(K_CODE) ?? "",
    };
  } catch {
    return { base: "", code: "" };
  }
}

export function saveSession(s: Session): void {
  try {
    localStorage.setItem(K_HOST, s.base);
    localStorage.setItem(K_CODE, s.code);
  } catch {
    /* abaikan */
  }
}

export function clearSession(): void {
  try {
    localStorage.removeItem(K_HOST);
    localStorage.removeItem(K_CODE);
  } catch {
    /* abaikan */
  }
}

/** Kunci layout: per-game bila gameId diberikan, global sebagai fallback lama. */
function layoutKey(gameId?: string | null): string {
  return gameId ? `${K_LAYOUT}.game.${gameId}` : K_LAYOUT;
}

export function loadLayout<T>(fallback: T, gameId?: string | null): T {
  try {
    const raw = localStorage.getItem(layoutKey(gameId));
    if (raw) return JSON.parse(raw) as T;
  } catch {
    /* abaikan */
  }
  return fallback;
}

export function saveLayout<T>(layout: T, gameId?: string | null): void {
  try {
    localStorage.setItem(layoutKey(gameId), JSON.stringify(layout));
  } catch {
    /* abaikan */
  }
}

// ---------------------------------------------------------- refresh rate

const K_HZ = "linuxplay.displayHz.v1";

/** 0 = Auto/Unlock (refresh tertinggi yang didukung layar HP). */
export type DisplayHz = 0 | 60 | 90 | 120;

export function displayHz(): DisplayHz {
  try {
    const v = Number(localStorage.getItem(K_HZ) ?? 0);
    return v === 60 || v === 90 || v === 120 ? v : 0;
  } catch {
    return 0;
  }
}

interface NativeRefreshBridge {
  setRefreshRate?: (hz: number) => void;
}

/** Simpan pilihan refresh rate + terapkan ke native Android bila tersedia
 *  (bridge `LinuxPlayNative` dari MainActivity; di browser biasa hanya tersimpan). */
export function applyDisplayHz(hz: DisplayHz = displayHz()): DisplayHz {
  try {
    localStorage.setItem(K_HZ, String(hz));
  } catch {
    /* abaikan */
  }
  try {
    const native = (window as unknown as { LinuxPlayNative?: NativeRefreshBridge })
      .LinuxPlayNative;
    native?.setRefreshRate?.(hz);
  } catch {
    /* abaikan */
  }
  return hz;
}
