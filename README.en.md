[Bahasa Indonesia](README.md) | **English**

# Agents AI Monitoring Real-Time

A small native desktop dashboard (Rust + egui/eframe) that shows how your
Hermes agent and 9router gateway are actually being used: token spend per
model, the latest routed requests, and a safe editor for the fallback provider
chain in `config.yaml`.

Everything runs **100% locally**. The dashboard only *reads* your SQLite
databases and `config.yaml` (read-only connections, `SQLITE_OPEN_READ_ONLY`).
The one exception is the Fallback Editor: when you explicitly press
**Save Changes**, it atomically rewrites the `fallback_providers` block in
`config.yaml` and creates a backup first. No telemetry, no network calls
other than the loopback probe to the local gateway.

## Features

- **Overview**
  - 4 responsive KPI cards: Input tokens, Output tokens, Cache read, Cache hit %
    (with a mini progress bar).
  - **Breakdown per Model** — tokens in / out / cache-read grouped by model and
    billing provider.
  - **Riwayat Request 9router** — the last 50 requests from the 9router
    `usageHistory` table with provider, model, token counts and status.
- **Fallback Editor**
  - Reorder / remove / add `fallback_providers` entries (dropdown from the
    gateway model list or manual input).
  - Comment-preserving patch: everything outside the `fallback_providers`
    block is left byte-for-byte intact.
  - Atomic write + automatic timestamped backup (`config.yaml.bak.…`).
  - `Naik` is disabled on the first row and `Turun` on the last row to prevent
    no-op edits; the `Hapus` button uses destructive styling.
- **Live Log** — tail of the agent log with All / Error / Fallback filters.
- **UI** — Light & Dark Bento theme (no neon glow), native Windows fonts
  (Segoe UI / Consolas), zoom control 85 %–150 %, responsive layout that fits
  any window size.

## Local-only & read-only guarantees

| What | How |
| --- | --- |
| SQLite access | opened with `SQLITE_OPEN_READ_ONLY` |
| Config read | plain `read_to_string`, only `fallback_providers` patched on Save |
| Network | only `GET http://127.0.0.1:20128/v1/models` (local gateway probe) |
| Secrets | never read, never stored, never logged |

Paths are resolved from the Windows environment at runtime — nothing is
hardcoded to a specific user:

| Target | Resolved from |
| --- | --- |
| `state.db` | `%LOCALAPPDATA%\hermes\state.db` |
| `config.yaml` | `%LOCALAPPDATA%\hermes\config.yaml` |
| `agent.log` | `%LOCALAPPDATA%\hermes\logs\agent.log` |
| 9router `data.sqlite` | `%APPDATA%\9router\db\data.sqlite` |
| gateway URL | `ROUTER_MODELS_URL` env var, default `http://127.0.0.1:20128/v1/models` |
| fonts | `%SystemRoot%\Fonts\segoeui.ttf` / `consola.ttf` |

## Requirements

- Windows 10/11
- Rust toolchain (stable, edition 2024)
- A local [Hermes](https://hermes-agent.nousresearch.com/docs) install and
  (optionally) a 9router gateway on `127.0.0.1:20128`

## Build & run (Windows)

```powershell
# from the repo root
powershell -ExecutionPolicy Bypass -File build.ps1
```

`build.ps1` uses the toolchain from the environment/PATH when present and only
falls back to `D:\rust-toolchain` if that folder exists. It then runs
`cargo build --release -j 2`.

The binary is at `target\release\agents_ai_monitoring_realtime.exe`.

Run the tests:

```powershell
powershell -ExecutionPolicy Bypass -File run_tests.ps1
```

## Project layout

```
src/main.rs          UI, data loading, theme, path resolution
src/config_patch.rs  comment-preserving YAML patch + atomic save (with tests)
build.ps1            Windows release build wrapper
run_tests.ps1        Windows test wrapper
```

## License

[MIT](LICENSE)
