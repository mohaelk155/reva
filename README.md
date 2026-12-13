# Reva

**Reverse engineering, on your machine, for your AI agent.**

Reva is a static analysis engine for Mach-O, ELF, PE and 16-bit DOS binaries
(ARM64 and x86-64) with its own decompiler and ARM64 emulator. It also handles
APKs, IPAs, .NET, Electron apps, firmware, network captures and 50 artifact
formats — and exposes everything to AI agents through **MCP** (105 tools).

Ghidra, IDA, Hopper and JEB ship as **optional** providers: Reva works without
any of them.

- **Rust core** · **Tauri 2 + React** desktop app · **`reva` CLI** · **MCP server**
- **No install needed** to analyze a binary — the CLI is a single executable
- Every result carries an **evidence object** with coverage and limitations

---

## Download

Prebuilt binaries are on the [Releases](../../releases) page:

| Platform | File |
|---|---|
| Windows x64 | `Reva_<version>_x64-setup.exe` / `reva-cli.exe` |
| macOS (universal) | `Reva_<version>_universal.dmg` |
| Linux x64 | `Reva_<version>_amd64.AppImage` / `reva-linux-x64` |

Build from source: [Build](#build).

---

## Quick start

```powershell
# CLI
reva-cli.exe info      C:\path\App       # format, sections, dylibs, classes
reva-cli.exe functions C:\path\App       # detected functions
reva-cli.exe decompile C:\path\App 0x10000449C
reva-cli.exe inspect   C:\path\anything  # auto-detects APK/.NET/WASM/firmware

# Desktop app
Reva.exe
```

English output: add `--lang en` to any command (or set `REVA_LANG=en`).

---

## MCP server (AI agents)

```powershell
reva-cli.exe mcp C:\path\App                 # stdio
reva-cli.exe mcp --http --port 8765          # POST/DELETE http://127.0.0.1:8765/mcp
reva-cli.exe setup -y                        # auto-register with your agent
```

Manual registration (Claude Desktop / Cursor / Codex / any MCP client):

```json
{
  "mcpServers": {
    "reva": {
      "command": "C:\\path\\reva-cli.exe",
      "args": ["mcp", "C:\\path\\App"]
    }
  }
}
```

**105 tools**, 6 guided prompts, `structuredContent` on every reply:

```jsonc
{
  "schema": "reva.evidence/1",
  "evidence_id": "ev_88c0993a4d76f31bd6871c7f",
  "normalized_result": { /* the answer */ },
  "coverage": { "status": "complete", "exhausted": true },
  "limitations": [ /* what could NOT be determined */ ]
}
```

Three states are kept separate: **OBSERVED**, **INFERRED**, **UNKNOWN**.
An empty list proves absence only when `coverage.status == "complete"`.

---

## What it analyzes

| Area | Coverage |
|---|---|
| **Natives** | Mach-O (iOS/macOS), ELF (Android/Linux), PE (Windows), 16-bit DOS · ARM64 + x86-64 |
| **Code** | Built-in decompiler (ARM64 → pseudo-C), ARM64 emulator, ObjC/Swift class & method recovery |
| **Apps** | APK/DEX, IPA, Theos .deb, .NET (ECMA-335, CIL), Electron/JS, stored websites |
| **Firmware** | uImage, FDT, SquashFS, gzip/xz/lzma, cpio, ext, UBI, JFFS2, TRX, UEFI |
| **Captures** | pcap/pcapng, HAR, SAZ, sigrok, plists, strace, Procmon CSV |
| **Artifacts** | 50+ formats: APK signatures, Flutter, GGUF, IL2CPP, Godot PCK, WASM, EVM, SQLite, Go, Rust, DWARF, … |
| **Runtime** | PTY processes, browser via CDP, Android via adb, Frida |

Optional providers: **Ghidra**, **IDA**, **Hopper**, **JEB** (via MCP bridges).

---

## Build

```bash
# Rust core + CLI (no GUI dependencies)
cargo build --release -p reva-cli

# Desktop app (needs the system WebView; Tauri prerequisites)
cd apps/desktop
cargo tauri build
```

Requirements: **Rust 1.80+**. The desktop app also needs Node 18+ and the
[Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) for your OS.

Tests:

```bash
cargo test            # core + CLI
cargo clippy --all
```

---

## Contributing

Issues and pull requests are welcome. Please keep the evidence contract intact:
every new tool must return `normalized_result`, `coverage` and `limitations`,
and must never claim more than it observed.

---

## License

Dual-licensed under either of

- **MIT** — see [LICENSE-MIT](LICENSE-MIT)
- **Apache-2.0** — see [LICENSE-APACHE](LICENSE-APACHE)

at your option.

---

## Credits

Built by **KabraxKing** — [t.me/KabraxKing](https://t.me/KabraxKing)
