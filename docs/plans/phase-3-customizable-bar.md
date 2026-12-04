# Phase 3: Customizable Bar & Docked Taskbar Mode

## Tujuan
Mengubah **Bar** dari panel auto-hide yang kaku menjadi panel/taskbar yang fleksibel: bisa dibuat **always-visible docked seperti Windows Taskbar** (mereserve area layar agar jendela tidak tertutup), bisa pilih gaya **Full edge-to-edge** atau **Floating**, bisa atur ketebalan/ukuran, serta **toggle dan atur urutan modul** yang ditampilkan.

## Rincian Perubahan

### 1. Skema Konfigurasi Bar (`BarConfig`)
Tambahkan `bar: BarConfig` ke `Config` (`src-tauri/src/config.rs` & `src/useConfig.ts`, semua field punya default yang mempertahankan perilaku saat ini):
```rust
pub struct BarConfig {
    /// "autohide" (default sekarang) | "docked" (always visible + reserve work area) | "floating_always"
    pub mode: String,
    /// "full" (edge-to-edge) | "floating" (mengambang dengan margin & rounded semua sisi)
    pub style: String,
    /// Ketebalan bar dalam design units (default 52, range 36..72)
    pub thickness: u32,
    /// Ukuran ikon aplikasi: "compact" | "normal" | "large"
    pub icon_size: String,
    /// Gaya daftar app: "icons" | "dots" | "pills" (ikon + label pendek saat horizontal)
    pub app_style: String,
    /// Daftar modul yang aktif dan urutannya
    pub modules: Vec<BarModule>,
}
```
Modul yang didukung (`BarModule`):
- `launcher` (tombol buka Launcher / Start)
- `workspaces` (workspace dots / switcher)
- `apps` (daftar jendela/aplikasi aktif)
- `media` (mini media indicator opsional di bar)
- `stats` (CPU/RAM ringkas opsional di bar)
- `tray` (system tray + Wi-Fi + baterai + power mode)
- `clock` (jam & tanggal)

### 2. Docked Mode & Work Area Reservation (`src-tauri`)
- **[NEW/MODIFY]** `src-tauri/src/taskbar.rs` & `src-tauri/src/edge.rs`:
  - Saat `bar.mode == "docked"` dan `panels.bar.enabled == true`:
    - Bar selalu `visible` & `pinned` (tidak auto-hide saat mouse menjauh).
    - Reserve area kerja monitor di sisi Bar menggunakan Windows AppBar API (`SHAppBarMessage` dengan `ABM_NEW` / `ABM_SETPOS` / `ABM_REMOVE`) sehingga jendela maximized biasa tidak tertimpa Bar.
    - Sinkronkan juga margin/work-area ke `vscroll-wm` jika WM aktif (dan pastikan `ABM_REMOVE` selalu dipanggil saat exit atau saat kembali ke `"autohide"` agar layar tidak pernah terkunci!).
  - Update `layout()` di `edge.rs`:
    - Gunakan `bar.thickness` untuk ukuran Bar (lebar saat `left`/`right`, tinggi saat `top`/`bottom`).
    - Jika `bar.style == "floating"`, beri margin luar (mis. `8px * u`) dan nonaktifkan *concave ears*.
    - Jika `bar.style == "full"` di mode `docked`, Bar menempel penuh dari ujung ke ujung (`x=0..mw` atau `y=0..mh`) seperti taskbar asli.

### 3. Modular Bar UI (`src/components/Bar.tsx` & `src/App.css`)
- **[MODIFY]** `src/components/Bar.tsx`:
  - Pecah bagian internal Bar menjadi renderer modul terpisah (`renderLauncher`, `renderWorkspaces`, `renderApps`, `renderMedia`, `renderStats`, `renderTray`, `renderClock`).
  - Render modul sesuai urutan di `cfg.bar.modules` (hanya yang aktif), dengan pembagian alignment natural (start / center-stretch untuk `apps` / end).
  - Tambahkan mode `app_style: "pills"` untuk Bar horizontal (`top`/`bottom`) yang menampilkan ikon + judul pendek seperti taskbar.
  - Terapkan class modifier: `bar--docked`, `bar--floating`, `bar--full`, serta CSS variable `--bar-thickness`.
- **[MODIFY]** `src/components/PanelSettings.tsx`:
  - Tambahkan bagian **Bar Customization**:
    - Mode: `Auto-hide` | `Docked (Taskbar)`
    - Style: `Full` | `Floating`
    - Slider **Thickness** (`36px` – `72px`) & **App Style** (`Icons` | `Dots` | `Pills`)
    - Daftar **Modules** dengan toggle ON/OFF dan tombol naik/turun (`↑` / `↓`) untuk mengatur urutan.

## Risiko & Mitigasi
- **Windows AppBar stuck saat crash**: daftarkan cleanup `ABM_REMOVE` di exit handler dan panic hook (dan bersihkan registrasi AppBar lama milik proses saat startup jika perlu).
- **Konflik dengan Windows Taskbar asli**: beri peringatan ringan di UI Settings jika user mengaktifkan `Docked` di sisi `bottom` sementara Windows taskbar belum di-hide/autohide.

## Verifikasi
- `cargo check --offline --manifest-path src-tauri\Cargo.toml` & `npm run build`.
- **Manual**:
  - Aktifkan `Docked` di `bottom` → maximize browser/Explorer → jendela berhenti tepat di atas Bar (tidak tertutup).
  - Pindah Bar ke `top`, `left`, `right` di mode `Docked` & `Floating` → layout & work area ikut berpindah rapi.
  - Toggle & reorder modul di Settings → Bar langsung update real-time.
  - Tutup ORUMI → work area Windows kembali normal 100%.
