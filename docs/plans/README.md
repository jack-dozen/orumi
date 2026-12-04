# ORUMI Customization Roadmap

Rencana pengembangan bertahap untuk menjadikan **ORUMI** lebih fleksibel, modular, dan mudah dikustomisasi — mulai dari pemangkasan fitur redundan, sistem tema & ekspor profil, kustomisasi Bar/Taskbar, Morphing Pill yang lebih matang, hingga pembersihan kode dan rebrand penuh ke `orumi`.

## Arsitektur & Alur Phase

```mermaid
flowchart LR
    P1["Phase 1<br/>Prune Activities"] --> P2["Phase 2<br/>Theme Engine & Profiles"]
    P2 --> P3["Phase 3<br/>Customizable Bar / Taskbar"]
    P3 --> P4["Phase 4<br/>Hybrid Morphing Pill"]
    P4 --> P5["Phase 5<br/>Cleanup & Rebrand"]
```

## Daftar Phase

| Phase | Dokumen | Fokus Utama | Target Versi |
| --- | --- | --- | --- |
| **Phase 1** | [phase-1-prune-activities.md](./phase-1-prune-activities.md) | Menghapus fitur `activities` yang redundan dengan Workspace Overview + Launcher, menghemat 1 WebView2 window | `0.1.x` |
| **Phase 2** | [phase-2-theme-and-profiles.md](./phase-2-theme-and-profiles.md) | Built-in Theme Presets (Everforest, Tokyo Night, Kanagawa, dll), External JSON themes, Visual Tweaks (radius, font, opacity), & Export/Import seluruh settings | `0.2.0-alpha` |
| **Phase 3** | [phase-3-customizable-bar.md](./phase-3-customizable-bar.md) | Mode Docked/Taskbar (always-visible + reserve work area), Full vs Floating, ketebalan, toggle & urutan modul Bar | `0.2.0-beta` |
| **Phase 4** | [phase-4-morphing-pill.md](./phase-4-morphing-pill.md) | Hybrid Morphing Pill (live status idle pill, animasi mulus, configurable panel routing) + Layout Presets | `0.2.0` |
| **Phase 5** | [phase-5-cleanup-and-rebrand.md](./phase-5-cleanup-and-rebrand.md) | Clean code, optimasi performa/memori, rename `edgeshell` → `orumi` (termasuk `vscroll-wm` & migrasi config) | `0.3.0` |

## Prinsip Kerja Setiap Phase
- Setiap phase harus meninggalkan build **hijau** (`cargo check` + `npm run build`) sebelum lanjut ke phase berikutnya.
- Perubahan config selalu **backward-compatible** menggunakan `#[serde(default)]` agar `config.json` lama tidak rusak.
- Hindari over-engineering: bangun fondasi yang dibutuhkan oleh phase berikutnya, jangan fitur spekulatif di luar scope.
