# Phase 4: Polished Hybrid Morphing Pill & Layout Presets

## Tujuan
Menghadirkan **Morphing Pill** yang jauh lebih rapi, mulus, dan fleksibel dibanding eksperimen awal di branch `feat/morphing-pill` — bukan sebagai mode shell kaku yang memaksa semua fitur masuk ke satu kotak, melainkan **Hybrid & Configurable Pill**:
- Berfungsi sebagai **Dynamic Island / Live Status Pill** (tampil ramping di tepi atas/bawah untuk media, notifikasi, volume/brightness OSD, clock/workspace).
- Morph secara mulus (tanpa kedip/lompat ukuran) ke tampilan expanded (**Dashboard**, **Media**, **Notifications**, **Quick Settings**).
- User bisa **memilih secara granular** panel mana saja (**Launcher**, **Alt+Tab Switcher**, **OSD**) yang ikut morph di dalam Pill vs tetap terbuka sebagai panel terpisah.
- Dilengkapi **Layout Presets** 1-klik agar user baru tidak bingung meracik kombinasi Bar + Pill.

## Pelajaran dari Branch `feat/morphing-pill` (`6ae0ec4`)
Hal-hal yang akan diperbaiki dari implementasi lama:
1. **Jangan paksa Overview & full Settings ke dalam Pill** secara default — keduanya butuh ruang lega; biarkan tetap jadi panel sendiri (atau opsional saja jika benar-benar diinginkan).
2. **Satu state machine morphing yang bersih**: pisahkan jelas state `hidden` → `idle_pill` → `toast` (OSD/notif singkat) → `expanded(view)` dengan transisi `width`, `height`, `border-radius`, dan `opacity` konten yang tersinkronisasi (fade-out/fade-in konten tidak bertabrakan dengan resize window).
3. **Zero-flicker window sizing**: window Notch/Pill di Rust memakai bounding box maksimal yang *click-through* di area transparan (`SetWindowRgn` atau hit-test region/WS_EX_TRANSPARENT di luar rect pill aktif), sehingga animasi morphing CSS `width`/`height`/`border-radius` berjalan 60fps mulus tanpa perlu memanggil `SetWindowPos` di setiap frame!

## Rincian Perubahan

### 1. Skema Konfigurasi Pill (`PillConfig`)
Tambahkan `pill: PillConfig` ke `Config` (`src-tauri/src/config.rs` & `src/useConfig.ts`):
```rust
pub struct PillConfig {
    /// "notch" (auto-hide klasik) | "pill_idle" (selalu tampil ramping saat ada aktivitas/selalu) | "pill_auto" (muncul saat ada media/OSD/notif/hover)
    pub mode: String,
    /// Konten saat idle pill: "clock" | "media" | "workspace" | "minimal"
    pub idle_content: String,
    /// Panel routing: fitur mana saja yang ikut morph di dalam Pill
    pub embed_osd: bool,       // Volume & Brightness OSD masuk ke Pill
    pub embed_notif: bool,     // Toast notifikasi masuk ke Pill
    pub embed_launcher: bool,  // Launcher ringkas morph di dalam Pill
    pub embed_switcher: bool,  // Alt+Tab Switcher morph di dalam Pill
    /// Gaya menempel: "attached" (menyatu tepi + concave ear) | "floating" (pill mengambang dengan gap)
    pub style: String,
}
```

### 2. Backend (`src-tauri/src/edge.rs`, `overlay.rs`, `altswitch.rs`, `notifications.rs`)
- **[MODIFY]** `src-tauri/src/edge.rs`:
  - Dukung `pill.mode` (`pill_idle` menjaga window notch tetap tampil dengan hit-rect selebar pill aktif saja; area di luar pill click-through).
  - Routing trigger: jika `pill.embed_osd` aktif, event volume/brightness dikirim ke window `notch` (alih-alih membuka `overlay`); jika `pill.embed_launcher` aktif, hotkey Launcher membuka view `launcher` di `notch`; jika `pill.embed_switcher` aktif, Alt+Tab membuka view `switcher` di `notch`.
  - Pastikan panel `launcher` / `switcher` / `overlay` tetap bisa dipakai normal kapan saja saat toggle `embed_*` dimatikan.

### 3. Frontend (`src/components/Notch.tsx`, `src/components/Launcher.tsx`, `src/components/Switcher.tsx`, `src/App.css`)
- **[MODIFY]** `src/components/Notch.tsx`:
  - Implementasi state machine morphing: `idle` (compact pill: live media visualizer/album mini, clock, atau workspace dot) ↔ `toast` (OSD volume/brightness bar atau notif masuk, auto-collapse setelah 1.8s–4s) ↔ `expanded` (`dashboard`, `media`, `notification`, `system`, `settings`, serta opsional `launcher` / `switcher`).
  - Koordinasikan ukuran kontainer pill dengan CSS spring easing (`cubic-bezier(0.22, 1, 0.36, 1)`) + crossfade isi konten yang halus.
- **[MODIFY]** `src/components/Launcher.tsx` & `src/components/Switcher.tsx`:
  - Ekstrak isi inti list/grid agar bisa dipakai baik di window standalone maupun embedded di dalam Pill tanpa duplikasi logika (hindari file monolitik 800 baris seperti `PillViews.tsx` lama).
- **[MODIFY]** `src/components/PanelSettings.tsx`:
  - Tambahkan bagian **Morphing Pill** (Mode, Style `Attached`/`Floating`, Idle Content, dan toggle routing `Embed OSD`, `Embed Notifications`, `Embed Launcher`, `Embed Alt+Tab Switcher`).
  - Tambahkan **Layout Presets** 1-klik di bagian atas tab Panels:
    1. **Classic ORUMI** (Edge auto-hide Bar kiri + Notch atas + Launcher bawah + Overlay kanan)
    2. **Taskbar + Island** (Docked Full Bar bawah + Floating Morphing Pill atas untuk Media/OSD/Notif + Launcher & Overview terpisah)
    3. **Minimal Pill** (Bar nonaktif + Floating Morphing Pill atas dengan Launcher, Switcher, OSD & Notif terintegrasi + Overview kiri)

## Verifikasi
- `cargo check --offline --manifest-path src-tauri\Cargo.toml` & `npm run build`.
- **Manual**:
  - Uji ketiga **Layout Presets** — transisi antar preset rapi tanpa panel saling bertumpuk atau nyangkut.
  - Putar musik → idle pill menampilkan mini album art + visualizer → hover/klik morph mulus ke Media/Dashboard tanpa kedip.
  - Tekan tombol Volume/Brightness dengan `embed_osd: true` → Pill melebar mulus menampilkan slider OSD lalu kembali ke idle.
  - Uji klik di area kosong kiri/kanan Pill saat idle → klik tembus ke aplikasi di belakangnya (tidak menghalangi titlebar/tab browser!).
