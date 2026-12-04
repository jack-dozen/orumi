# Phase 2: Theme Engine, Visual Tweaks & Profile Export/Import

## Tujuan
Menghadirkan sistem tema yang kaya dan fleksibel: **Built-in Theme Presets** populer, **External JSON Themes** yang bisa ditambah/di-share user, **Visual Tweaks** global (corner radius, surface opacity/style, font), serta **Export/Import seluruh settings** sebagai satu file profil JSON.

## Rincian Perubahan

### 1. Skema Theme Preset (Built-in + External)
Format file tema JSON (`%APPDATA%\<id>\themes\*.json`):
```json
{
  "id": "everforest-dark",
  "name": "Everforest Dark",
  "appearance": "dark",
  "colors": {
    "bg0": "#272e33",
    "bg1": "#2e383c",
    "fg": "#d3c6aa",
    "accent": "#a7c080"
  },
  "visual": {
    "radius": "rounded",
    "font_family": null,
    "surface_opacity": 0.94
  }
}
```

#### Built-in Presets (awal)
- **Wallpaper Auto** (dinamis Material You dari wallpaper)
- **Windows Native** (ikut mode dark/light & accent Windows)
- **Everforest Dark** & **Everforest Light**
- **Tokyo Night** & **Tokyo Night Storm**
- **Kanagawa Wave** & **Kanagawa Dragon**
- **Catppuccin Mocha** & **Catppuccin Latte**
- **Gruvbox Dark** & **Gruvbox Light**
- **Nord**
- **Rosé Pine** & **Rosé Pine Dawn**
- **Dracula**
- **One Dark**

### 2. Visual Tweaks Global (`Config`)
Tambahkan ke `Config` (`src-tauri/src/config.rs` & `src/useConfig.ts`, semua dengan `#[serde(default)]`):
- `theme_preset: String` (`"auto"` | `"windows"` | `"custom"` | `<preset-id>`)
- `corner_radius: "sharp" | "soft" | "rounded" | "pill"` (dipetakan ke CSS variables `--radius-panel`, `--radius-card`, `--radius-item`)
- `surface_opacity: f32` (0.65–1.0 untuk mode non-Mica / translucent tint)
- `font_family: String` (kosong = default sistem, atau pilih preset font seperti Segoe UI Variable, Inter, JetBrains Mono, atau ketik nama font lokal)

### 3. External Themes & Profile Export/Import (Backend `src-tauri`)
- **[NEW]** `src-tauri/src/themes_store.rs` (atau di `src-tauri/src/theme.rs`):
  - `list_external_themes()` — scan `%APPDATA%\<id>\themes\*.json`, validasi hex & field, return list `ThemePreset`.
  - `save_external_theme(preset)` — simpan tema custom user sebagai `<id>.json`.
  - `delete_external_theme(id)` — hapus tema custom.
  - `open_themes_folder()` — buka folder `themes/` di Explorer.
- **[MODIFY]** `src-tauri/src/config.rs`:
  - `export_profile()` — kembalikan JSON lengkap (berisi `schema_version`, `config`, dan optional active custom theme) atau tulis ke file yang dipilih user.
  - `import_profile(json)` — validasi, merge dengan default untuk field baru, simpan `config.json`, dan broadcast `config-changed` + re-apply layout/theme/hotkeys.
- **[MODIFY]** `src-tauri/src/wm_ipc.rs`:
  - Pastikan `sync_theme_colors` ikut mengirim warna aktif dari preset ke `vscroll-wm` (focus border, snap assist).

### 4. Frontend (`src/theme.ts`, `src/components/Settings.tsx`, `src/App.css`)
- **[NEW]** `src/themePresets.ts`: definisi palet built-in presets + tipe `ThemePreset`.
- **[MODIFY]** `src/theme.ts`:
  - Terapkan CSS variables `--radius-panel`, `--radius-card`, `--radius-item`, `--surface-opacity`, dan `--font-ui` ke `:root`.
  - Saat `theme_preset` dipilih, isi warna dasar; jika user mengubah salah satu slot warna manual, otomatis jadi override (atau `custom`) tanpa merusak preset aslinya.
- **[MODIFY]** `src/components/Settings.tsx` (`ColorSettings` + `AppSettings`):
  - Grid **Theme Presets** dengan preview swatch 4 warna (bg0, bg1, fg, accent) + badge `Built-in` / `Custom`.
  - Tombol **Save as Theme** & **Open Themes Folder**.
  - Kontrol **Corner Radius**, **Surface Opacity**, dan **Font Family**.
  - Bagian **Backup & Profile**: tombol **Export Settings (JSON)** dan **Import Settings (JSON)** (bisa via clipboard atau file picker).
- **[MODIFY]** `src/App.css`: migrasi hardcoded `border-radius` utama pada panel/card/tile agar memakai token `--radius-*` sehingga tweak radius terasa seragam di seluruh ORUMI.

## Verifikasi
- `cargo check --offline --manifest-path src-tauri\Cargo.toml` & `npm run build`.
- **Manual**:
  - Klik Everforest / Tokyo Night / Kanagawa → seluruh panel (Bar, Notch, Launcher, Overview, Overlay) langsung berubah warna secara live.
  - Tambah file `.json` baru di folder `themes/` → muncul di daftar preset setelah refresh.
  - Ubah Corner Radius & Font → terlihat langsung di semua panel.
  - Export settings → ubah beberapa setting → Import kembali → semua setting kembali persis seperti semula.
