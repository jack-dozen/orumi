# Phase 5: Cleanup, Optimization & Rebrand (`edgeshell` → `orumi`)

## Tujuan
Setelah seluruh fitur kustomisasi (Phase 1–4) stabil dan sudah dipakai harian, lakukan satu pass pembersihan kode, optimasi terukur, dan rebrand penuh dari `edgeshell` ke `orumi` sebelum rilis versi baru.

## Rincian Perubahan

### 1. Cleanup & Optimization
- Audit seluruh dead code, CSS tak terpakai (terutama sisa style `activities` atau override lama), dan duplikasi logika antara Bar/Pill/Launcher.
- Audit ukuran bundle JS (`vite build` saat ini > 500 kB pada main chunk) → pertimbangkan lazy-load (`React.lazy`) per route window/view (`Settings`, `WallpaperPicker`, `WmCheatsheet`, `WmOverview`) agar setiap window WebView2 hanya memuat kode yang benar-benar dipakainya (memangkas RAM & waktu startup tiap window).
- Audit polling & listener di Rust/React saat panel tersembunyi (pastikan tidak ada timer/polling aktif ketika panel/fitur dimatikan).

### 2. Rebrand Penuh `edgeshell` → `orumi`
Penggantian dilakukan **serentak** agar tidak ada path atau IPC yang putus:
- **Identitas aplikasi & paket**:
  - `src-tauri/tauri.conf.json`: `productName` → `"ORUMI"`, `identifier` → `"com.orumi.shell"` (atau pilihan final user), `title` semua window `edgeshell-*` → `orumi-*`.
  - `package.json`: `"name": "orumi"`.
  - `src-tauri/Cargo.toml` & `src-tauri/src/main.rs`: `name = "orumi"`, `orumi_lib`.
- **Sidecar `vscroll-wm`**:
  - `vscroll-wm/src/config.rs` & `vscroll-wm/src/rules.rs`: ganti `"com.example.edgeshell"` → identifier baru (plus fallback baca folder lama jika folder baru belum ada, atau migrasi satu kali).
- **Migrasi config lokal otomatis (opsional tapi sangat nyaman)**:
  - Saat startup pertama setelah rebrand, jika `%APPDATA%\com.orumi.shell\config.json` belum ada tetapi `%APPDATA%\com.example.edgeshell\config.json` ada, salin otomatis (`config.json`, `vscroll-wm.conf`, `vscroll-wm.ignore`, `themes/`) agar pengaturan user tidak hilang.
- **Sisa string internal**:
  - `src-tauri/src/lib.rs` (tooltip tray `"ORUMI"`), `src-tauri/src/edge.rs` (`orumi-border`), `src-tauri/src/icons.rs` (`orumi-icons`), `src-tauri/src/theme.rs` (`orumi-mica`).

### 3. Versioning
- Sinkronkan versi di:
  - `package.json`
  - `src-tauri/Cargo.toml`
  - `src-tauri/tauri.conf.json`
- Perbarui `CHANGES.md` dengan ringkasan perubahan per phase.

## Verifikasi
- `cargo check --offline --manifest-path src-tauri\Cargo.toml` — 0 error, 0 warning.
- `cargo check --offline --manifest-path vscroll-wm\Cargo.toml` — 0 error, 0 warning.
- `npm run build` — 0 error, cek pengurangan ukuran chunk utama.
- **Manual**:
  - Jalankan app hasil build → config lama termigrasi otomatis, `vscroll-wm` membaca config dari folder baru, tray tooltip & title window tampil sebagai `ORUMI`.
