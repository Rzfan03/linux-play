/** PS5-style UI sounds. Clone node agar bunyi cepat bisa tumpang tindih. */

const SFX = {
  start: "sfx/ps5_start.mp3",
  back: "sfx/ps5-back-button.mp3",
  notify: "sfx/ps5-notification.mp3",
  select: "sfx/ps5-selection-button.mp3",
  scroll: "sfx/ps5-scroll.mp3",
} as const;

export type SfxName = keyof typeof SFX;

const cache: Partial<Record<SfxName, HTMLAudioElement>> = {};

export function playSfx(name: SfxName, volume = 0.5): void {
  try {
    let base = cache[name];
    if (!base) {
      base = new Audio(`${import.meta.env.BASE_URL}${SFX[name]}`);
      base.preload = "auto";
      base.volume = volume;
      cache[name] = base;
    }
    const a = base.cloneNode(true) as HTMLAudioElement;
    a.volume = volume;
    void a.play().catch(() => {});
  } catch {
    /* audio diblokir browser — senyap saja */
  }
}
