# Linux Play

Stream layar laptop Linux ke HP Android lewat LAN, dengan controller di layar HP.
Host adalah aplikasi Rust + GPUI (fullscreen). Client adalah APK Capacitor + SolidJS.

## Build

Semua build dirilis lewat GitHub Actions (push ke `main`):

- **Host (Linux)** — artefak `linux-play-host-linux`
- **Client APK** — artefak `linux-play-client-debug-apk`

## Pakai

1. Jalankan host sampai server LAN aktif. Pairing code tampil di tab **Host**.
2. Install APK di HP, sambungkan ke Wi-Fi yang sama.
3. Di HP: masukkan alamat host (`IP:47654`) + pairing code, tekan **Pair**.
4. Di host, tekan **Pair** pada perangkat HP.
5. Pilih game di HP → **Play on host**.

Streaming WebRTC (capture layar host → HP) masih dalam pengembangan; client saat ini
menampilkan preview artwork + controller yang bisa diedit layout-nya.

## Troubleshooting

- `MIRROR_WINDOWED=1` — jalankan host berjendela (bukan fullscreen).
- `MIRROR_AUTOSTART=1` — server LAN langsung menyala saat host dibuka.
- Data host: `~/.local/share/mirror-host/` (`games.json`, `settings.json`, `runners/`).
