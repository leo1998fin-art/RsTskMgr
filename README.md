# RsTskMgr

Fast, lightweight Windows 11-style Task Manager rewritten in **Rust + WebView2** — featuring multi-hour persistent performance charts, load analytics, an animated system tray icon, real 32×32 executable icons, and automatic RU/EN localization.

> **Кратко (RU):** Быстрый и лёгкий диспетчер задач в стиле Windows 11 на **Rust + WebView2**. Один исполняемый файл (~1.7 МБ), многочасовые сохраняемые графики нагрузки, аналитика пиков, анимированная иконка «уровня воды» в трее, настоящие иконки процессов 32×32 и автоматический выбор языка (RU/EN).

---

## Features

- **Rust + WebView2** — Native Win32/Rust telemetry backend paired with a crisp HTML/CSS/JS frontend rendered via Microsoft Edge WebView2 (`wry` + `tao`).
- **~1.7 MB Single Executable** — Release builds use LTO, `opt-level = 3`, single codegen unit, and symbol stripping for a tiny standalone binary.
- **Multi-Hour Persistent Charts** — Historical CPU, memory, disk, and network metrics are persisted across sessions so you can inspect trends over hours.
- **Load Analytics** — Spot sustained load, spikes, and top resource consumers over time.
- **Animated Tray Water Icon** — Live system tray icon with an animated water-level indicator reflecting current system load.
- **Real 32×32 Executable Icons** — Extracts authentic 32×32 icons directly from running executables via Win32 APIs.
- **Auto-Language (RU / EN)** — Automatically adapts the UI language between Russian and English based on the system locale.

## Requirements

- **Windows 10 or Windows 11** (64-bit)
- **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11 and most Windows 10 systems)
- **Rust toolchain** (with MSVC target, supporting Edition 2024)
- **Visual Studio Build Tools** (Desktop development with C++ / Windows SDK)

## Build Instructions

```powershell
# Clone the repository
git clone https://github.com/your-org/rust-task-manager.git
cd rust-task-manager

# Type-check
cargo check

# Build optimized release binary
cargo build --release
```

The compiled executable will be located at:

```
target\release\rust-task-manager.exe
```

You can optionally rename or copy it to `RsTskMgr.exe`.

## Project Structure

```text
rust-task-manager/
├── assets/
│   ├── app.ico          # Application icon
│   └── app.rc           # Windows resource script
├── src/
│   ├── main.rs          # Entry point, window & WebView2 setup, IPC
│   ├── telemetry.rs     # System & process metrics collection
│   ├── history.rs       # Multi-hour persistent metrics history
│   ├── tray.rs          # Animated system tray water icon
│   ├── win32.rs         # Win32 API helpers (icons, services, windowing)
│   └── types.rs         # Shared serializable data types
├── ui/
│   ├── index.html       # Frontend layout
│   ├── style.css        # Windows 11-inspired styling
│   └── app.js           # Charts, process table, analytics & i18n
├── build.rs             # Build script (Windows resource embedding)
├── Cargo.toml           # Crate manifest & release profile
└── .github/workflows/
    └── ci.yml           # GitHub Actions CI workflow
```

## Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+F` | Focus process search box |
| `Delete` | Terminate selected process |
| `Esc` | Clear search / close dialogs |
| `F5` | Force refresh |

## Contributing

Contributions are welcome! Please see [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines on reporting issues and submitting pull requests.

## License

This project is licensed under the [MIT License](LICENSE) © 2027 RsTskMgr Contributors.
