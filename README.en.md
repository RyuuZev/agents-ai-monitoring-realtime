[Bahasa Indonesia](README.md) | **English**

# Agents AI Monitoring Real-Time

A desktop dashboard for monitoring Hermes agent and 9router gateway usage in one place. View token usage, recent requests, and agent logs without inspecting databases manually.

The application runs locally on Windows. Databases are opened in read-only mode, and `config.yaml` is changed only when you save edits through the Fallback Editor.

## Features

- **Usage overview** — total input and output tokens, cache usage, and usage grouped by model and provider.
- **Request history** — up to 50 recent 9router requests, including model, provider, token count, and status.
- **Live Log** — monitor agent logs with filters for all messages, errors, or fallback events.
- **Fallback Editor** — add, remove, and reorder `fallback_providers` in `config.yaml`. Other content and comments are preserved, and a backup is created before saving.
- **Flexible interface** — light and dark themes, zoom controls, and a responsive layout that adapts to the window size.

## Privacy and data access

Your data stays on your local computer. The application sends no telemetry and does not read or store secrets. Network access is limited to fetching the model list from the local gateway.

| Data | Location |
| --- | --- |
| Hermes database (`state.db`) | `%LOCALAPPDATA%\hermes\state.db` |
| Hermes configuration (`config.yaml`) | `%LOCALAPPDATA%\hermes\config.yaml` |
| Agent log (`agent.log`) | `%LOCALAPPDATA%\hermes\logs\agent.log` |
| 9router database (`data.sqlite`) | `%APPDATA%\9router\db\data.sqlite` |
| Gateway model list | `ROUTER_MODELS_URL`, default `http://127.0.0.1:20128/v1/models` |

SQLite databases are opened with read-only connections. When you save changes in the Fallback Editor, the application atomically updates the `fallback_providers` block and creates a timestamped backup beside `config.yaml`.

## Requirements

- Windows 10 or 11
- Rust stable with edition 2024
- A local [Hermes](https://hermes-agent.nousresearch.com/docs) installation
- A local 9router gateway is optional; it is required to view 9router request data and fetch the gateway model list

## Build and run

From the repository root, run PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

After the build completes, run the application:

```text
target\release\agents_ai_monitoring_realtime.exe
```

## Run tests

```powershell
powershell -ExecutionPolicy Bypass -File run_tests.ps1
```

## Project structure

```text
src/main.rs          UI, data loading, theme, and path resolution
src/config_patch.rs  comment-preserving YAML patch and atomic save
build.ps1            Windows build script
run_tests.ps1        Windows test script
```

## License

[MIT](LICENSE)
