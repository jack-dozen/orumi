# Phase 1: Prune Activities

## Tujuan
Menghapus fitur **Activities** (fullscreen app + window overview) karena fungsinya sudah ter-cover oleh **Workspace Overview** (`WmOverview`) dan **Launcher** (yang sekarang juga menampilkan item Desktop).

## Manfaat Langsung
- Menghilangkan 1 window WebView2 permanen (`activities`) → penghematan RAM & startup lebih ringan.
- Menyederhanakan routing tombol `Win` dan gesture touchpad swipe-up.
- Mengurangi surface area kode sebelum masuk perubahan besar di Phase 2–4.

## Rincian Perubahan

### 1. Backend (`src-tauri`)
- **[DELETE]** `src-tauri/src/activities/` (`mod.rs`, `thumbs.rs`, `winkey.rs`, `workspaces.rs`) — *Catatan*: pindahkan `winkey.rs` (hook tombol Win) dan `workspaces.rs` (`ws_list`, `ws_switch`, `ws_move_window`, dll) ke modul terpisah di `src-tauri/src/` sebelum menghapus folder `activities/` karena masih dipakai oleh `Bar`, `WmOverview`, dan tombol `Win` → Launcher!
- **[MODIFY]** `src-tauri/tauri.conf.json`: hapus entri window `activities`.
- **[MODIFY]** `src-tauri/src/lib.rs`: hapus deklarasi `mod activities`, setup window `activities`, dan command khusus `activities_open` / `activities_close` (pertahankan command `ws_*` dan `winkey`).
- **[MODIFY]** `src-tauri/src/config.rs`:
  - Hapus field `activities` dari `PanelsConfig` (gunakan `#[serde(default)]` / abaikan field lama saat deserialize agar `config.json` lama tetap terbaca).
  - Ubah default `win_key_action`: hanya `"launcher"` atau `"overview"` (fallback dari `"activities"` → `"launcher"`).
  - Ubah `touchpad_swipe_up`: `"overview"` (atau `"launcher"` / `"off"`), fallback `"activities"` → `"overview"`.
- **[MODIFY]** `src-tauri/src/edge.rs`, `altswitch.rs`, `touchpad.rs`, `wm_ipc.rs`, `capture.rs`, `previews.rs`, `winlist.rs`: bersihkan semua referensi ke window/state `"activities"`.

### 2. Frontend (`src`)
- **[DELETE]** `src/activities/` (`Activities.tsx`, `activities.css`, `useActivities.ts`, `StartupSplash.tsx` — *catatan*: jika `StartupSplash.tsx` masih dipakai untuk animasi startup, pindahkan ke `src/components/StartupSplash.tsx`!).
- **[NEW/MOVE]** Pindahkan tipe `Workspace` (yang saat ini di-import oleh `Bar.tsx` dari `../activities/useActivities`) ke `src/useWorkspaces.ts` atau `src/types.ts`.
- **[MODIFY]** `src/App.tsx`: hapus route window `"activities"`.
- **[MODIFY]** `src/useConfig.ts`: hapus `panels.activities`, perbarui tipe `win_key_action` & `touchpad_swipe_up`.
- **[MODIFY]** `src/components/PanelSettings.tsx` & `src/components/Settings.tsx`: hapus toggle Activities dan opsi `"activities"` pada dropdown Win key / Touchpad swipe-up.
- **[MODIFY]** `src/components/Bar.tsx` & `src/theme.ts`: update import `Workspace` dan hapus referensi label `"activities"`.

## Verifikasi
- `cargo check --offline --manifest-path src-tauri\Cargo.toml` — 0 error, 0 warning.
- `npm run build` (`tsc && vite build`) — 0 error.
- **Manual**:
  - Startup app berjalan normal tanpa error window hilang.
  - Tombol `Win` membuka Launcher (atau Overview sesuai setting).
  - Touchpad swipe-up membuka Workspace Overview.
  - Bar workspace dots & `WmOverview` tetap berfungsi normal.
