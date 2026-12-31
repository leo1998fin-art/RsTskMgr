# Contributing to RsTskMgr

Thank you for your interest in contributing to **RsTskMgr**! Every bug report, feature suggestion, and pull request helps make the project better.

## Getting Started

1. Fork the repository and clone your fork locally.
2. Ensure you have:
   - Windows 10/11 (64-bit)
   - Rust (MSVC toolchain, Edition 2024)
   - Visual Studio Build Tools with the Windows SDK
   - Microsoft Edge WebView2 Runtime
3. Verify everything compiles:
   ```powershell
   cargo check
   ```

## Making Changes

- Create a feature or fix branch from `main`.
- Keep changes focused and minimal.
- Follow existing code style in `src/` (Rust) and `ui/` (HTML/CSS/JS).
- Run `cargo check` and `cargo build --release` before opening a pull request.
- If you add or change user-facing text, please keep both **English (EN)** and **Russian (RU)** strings updated.

## Submitting a Pull Request

1. Push your branch to your fork.
2. Open a Pull Request describing what changed and why.
3. Wait for the `windows-latest` CI workflow to pass.

## Reporting Issues

When opening an issue, please include:
- Windows version (e.g., Windows 11 23H2)
- Steps to reproduce the issue
- Expected vs. actual behavior
- Screenshots or error messages, if applicable

## License

By contributing, you agree that your contributions will be licensed under the [MIT License](LICENSE).
