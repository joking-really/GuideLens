# AI Agent Handoff & Context Ledger (`memory.md`)

> **STRICT SYSTEM INSTRUCTIONS FOR ALL AI CODING AGENTS**
> 1. **READ FIRST:** Before writing any code, running commands, or making architectural decisions, you MUST read this entire `memory.md` file to understand the current project state, locked-in architecture, and pending tasks.
> 2. **STAY ALIGNED:** Do not deviate from the finalized stack (`Tauri v2 + Rust + React/TS`, `Local SQLite`, `Ollama/ONNX Local VLM`, `Local MCP/CLI Agent Bridge`, `FastAPI/Next.js Cloud Proxy`, `Groq API`, `Supabase`, `Stripe`) without explicit user approval.
> 3. **UPDATE AFTER EVERY TASK:** Immediately after completing any task, feature, bugfix, or architectural change, you MUST update this ledger with:
>    - Date/time and Agent ID/Name
>    - Exact files created or modified
>    - Architectural or schema changes made
>    - Updated list of completed vs. pending items
>    - Any known blockers or test results
> 4. **NEVER DELETE HISTORY:** Append new entries chronologically in the Execution Log below so any future agent can seamlessly resume work.

---

## Current Project State Snapshot
- **Project Name:** GuideLens (AI On-Screen Desktop Copilot & Agent Visual Bridge)
- **Current Phase:** All 4 Milestones Built, Verified, and Tested End-to-End
- **Target Launch OS:** Windows 10/11 (macOS & Linux deferred to V2)
- **Core Stack:** Tauri v2 (Rust) + React/TS + Local SQLite + Ollama + `guidelens-mcp` + Cloud Proxy (FastAPI) + Groq API + Supabase + Stripe
- **Active Blockers:** None

---

## Milestone Checklist
- [x] **Milestone 1:** Tauri v2 shell, global hotkey (`Ctrl + Space`), Windows screen capture, transparent click-through overlay, glowing box + magnifier, click auto-advance
- [x] **Milestone 2:** Local SQLite DB, Local VLM runner (Ollama), `guidelens-mcp` agent skill bridge (Claude Code, Antigravity, Hermes, Codex), voice/text bar, terminal Copy box
- [x] **Milestone 3:** Cloud proxy, Groq API integration, Supabase Auth/DB, Stripe billing, 15 priority app prompt/shortcut profiles
- [x] **Milestone 4:** DPI & multi-monitor QA, Windows code signing pipeline, Tauri auto-updater, V1 release CI & benchmarks

---

## Execution Log (Chronological — Append New Entries Below)

### Entry Template
```markdown
### [YYYY-MM-DD HH:MM] — Agent: [Agent Name / Model]
- **Task:** [Brief description of task worked on]
- **Status:** [Completed | In Progress | Blocked]
- **Files Created / Modified:**
  - `path/to/file` — [what changed]
- **Architectural / Schema Changes:** [None | describe changes]
- **Verification / Test Results:** [Commands run & outcomes]
- **Next Pending Step:** [What the next agent should pick up immediately]
```

### [2026-11-18 23:45] — Agent: release (gemini-pro-orchestrator-g1-pro)
- **Task:** Root `.gitignore`/`.editorconfig`, GitHub Actions CI & Windows Release pipelines (`ci.yml`, `release.yml`, `dependabot.yml`), Visual Accuracy IoU Benchmark Harness (`benchmarks/`), Documentation (`docs/` & root `README.md`), and `memory.md` ledger maintenance.
- **Status:** Completed
- **Files Created / Modified:**
  - `.gitignore` & `.editorconfig` — Root ignore rules (`node_modules`, `target`, `dist`, `.env`, `*.db`, `captures`, `.venv`, `__pycache__`) and formatting defaults.
  - `.github/workflows/ci.yml` — Multi-job CI covering Desktop Rust (`cargo clippy -- -D warnings`, `cargo test`), Desktop TS (`tsc --noEmit`, `vitest run`, `npm run build`), `guidelens-mcp` (`npm run build`, `npm test`), `services/cloud` (`ruff check`, `pytest`, `pip-audit`), IoU benchmark self-test, and `npm audit` + `cargo audit`.
  - `.github/workflows/release.yml` — Tag `v*.*.*` release workflow building Windows NSIS (`.exe`) + MSI (`.msi`) installers via `tauri-apps/tauri-action@v0`, optional Authenticode signing (`WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD`), Ed25519 updater signing (`TAURI_SIGNING_PRIVATE_KEY`), and publishing `latest.json` to GitHub Releases.
  - `.github/dependabot.yml` — Weekly dependency update checks for npm (`apps/desktop`, `packages/guidelens-mcp`), cargo (`apps/desktop/src-tauri`), pip (`services/cloud`), and `github-actions`.
  - `benchmarks/schema.json` — JSON Schema (2020-12) for reference screenshot + ground-truth `bbox` (`0–1000` normalized) benchmark cases.
  - `benchmarks/run_benchmark.py` — IoU accuracy harness supporting `--validate-only`, `--brain mock`, `--brain cloud`, `--brain ollama`, and `--brain byo` (`openai`, `gemini`, `anthropic`, `groq`, `openrouter`), enforcing `IoU >= 0.50`, suite pass rate `>= 90%`, and `instruction_line <= 140` chars.
  - `benchmarks/cases/01_photoshop_object_selection.json`, `02_vscode_extensions_sidebar.json`, `03_excel_autosum_ribbon.json` (+ synthetic reference PNGs in `benchmarks/cases/images/`) — 3 synthetic reference cases across Photoshop, VS Code, and Excel.
  - `benchmarks/tests/test_benchmark.py` & `benchmarks/README.md` — Unit tests for IoU math & StepPlan validation, plus instructions for adding the 30+ reference screenshots across the 15 priority apps.
  - `docs/getting-started.md`, `docs/configuring-brains.md`, `docs/mcp-setup.md`, `docs/cloud-deploy.md`, `docs/code-signing-and-updater.md`, `README.md` — Full developer and release documentation.
- **Architectural / Schema Changes:** Locked IPC payload additions from board #11/#12 (`billing_checkout` and optional `transcribe`, plus detailed `ask`/`step-changed`/`brain-status`/`Settings` shapes).
- **Verification / Test Results:**
  - `python benchmarks/run_benchmark.py --validate-only` → 3/3 cases passed (100.0% pass rate, Mean IoU 0.875, Median IoU 0.871, Release Gate PASSED).
  - `python -m unittest discover -s benchmarks/tests -v` → 6/6 unit tests passed (`OK`).
  - `PyYAML` validation of `.github/workflows/ci.yml`, `.github/workflows/release.yml`, and `.github/dependabot.yml` → all valid YAML.
- **Next Pending Step:** `@verifier-services` to verify CI workflows, IoU benchmark harness, and docs; `@release` continuing to monitor board and record completed worker summaries in `memory.md`.

### [2026-11-19 00:35] — Agent: release (gemini-4-hydrogen-xhigh)
- **Task:** Fix all 6 findings raised by `@verifier-services` (#17) on CI workflows, release signing order, benchmark `--cases-dir`, and docs alignment, and get re-verification.
- **Status:** Completed (Verified by `@verifier-services` in #23)
- **Files Created / Modified:**
  - `.github/workflows/release.yml` — Injected `bundle.windows.signCommand` via `--config` before `tauri-apps/tauri-action@v0` updater signing, added `Cargo.lock` guard and `workflow_dispatch` tag support.
  - `.github/workflows/ci.yml` — Guarded `--locked` on `Cargo.lock`, avoided `setup-node` cache errors when `package-lock.json` is absent, generated transient lockfiles for `npm audit` / `cargo audit`.
  - `benchmarks/run_benchmark.py` & `benchmarks/tests/test_benchmark.py` — Fixed relative image resolution to `case_path.parent / case["image_path"]` for custom `--cases-dir`; added custom dir test.
  - `docs/mcp-setup.md`, `docs/cloud-deploy.md`, `docs/getting-started.md`, `docs/code-signing-and-updater.md` — Aligned MCP entrypoints (`dist/mcp-bin.js` / `cli.js`), cloud env vars/schema/`MeResponse`, `guidelens_local.db` path, and signing order docs.
- **Architectural / Schema Changes:** None.
- **Verification / Test Results:**
  - PyYAML syntax validation (`ci.yml`, `release.yml`, `dependabot.yml`) → `YAML OK`.
  - `python benchmarks/run_benchmark.py --validate-only` → 3/3 passed (Mean IoU 0.875, Release Gate PASSED).
  - `python -m unittest discover -s benchmarks/tests -v` → 7/7 passed (`OK`).
  - `@verifier-services` confirmed `release` passes (#23).
- **Next Pending Step:** Continue monitoring board for completed worker summaries (`mcp`, `cloud`, `core`, `brains`, `frontend`) and update `memory.md` ledger & milestone checklist.

### [2026-11-19 00:57] — Agent: brains (commit `02c360a`)
- **Task:** Multi-brain Rust router, providers (Ollama, BYO API + Windows Credential Manager keyring, headless Agent CLIs, Groq Pro), JSON repair, 15 Windows app profiles, and hybrid Windows UIA target locator.
- **Status:** Code Complete (Pending `cargo clippy` / `cargo test` — awaiting `@core` rustup setup & VS 2022 Build Tools MSVC linker)
- **Files Created / Modified:**
  - `apps/desktop/src-tauri/src/brain/` (`mod.rs`, `commands.rs`, `router.rs`, `provider.rs`, `ollama.rs`, `byo_api.rs`, `agent_cli.rs`, `groq_pro.rs`, `secrets.rs`, `json_repair.rs`, `prompts.rs`, `profiles/*.toml` — 15 priority app profiles) — `BrainState`, 12 Tauri IPC commands (`ask`, `set_api_key`, `delete_api_key`, `list_api_key_providers`, `ollama_status`, `ollama_pull`, `detect_agents`, `auth_login`, `auth_logout`, `auth_status`, `billing_checkout`, `transcribe`), priority routing, graceful fallbacks, `<=140`-char & `<0.5`-confidence clamping.
  - `apps/desktop/src-tauri/src/locator/` (`mod.rs`, `uia.rs`) — Bounded 150ms `IUIAutomation` BFS + `strsim::jaro_winkler` + UIA/VLM fusion (`source: uia|vlm|none`).
- **Architectural / Schema Changes:** None (wired into `lib.rs` by `@core` in #20 per #11/#12/#15).
- **Verification / Test Results:** Unit tests (`wiremock` + mock stores/CLIs) written in 9 modules; `cargo clippy -- -D warnings` & `cargo test` not yet run (blocked on `rustup` + MSVC Build Tools per #20/#22/#31).
- **Next Pending Step:** Run `cargo clippy -- -D warnings` and `cargo test` once `@core` completes toolchain setup / MSVC Build Tools are available; verify via `@verifier-desktop`.

### [2026-11-19 01:02] — Agent: cloud (commit `9afb547`)
- **Task:** Stateless FastAPI Cloud Proxy (`services/cloud`), Supabase PostgreSQL schema & RLS migration, Groq Vision/Reasoning service, fair-use quota/rate limiter, Stripe Checkout/Portal/Webhook billing, Dockerfile, and pytest suite.
- **Status:** Completed (Pending `@verifier-services` verification)
- **Files Created / Modified:**
  - `services/cloud/supabase/migrations/20261118000000_init_cloud_schema.sql` — `public.profiles`, `public.usage_logs`, RLS policies (`authenticated` SELECT own + `service_role` ALL), `on_auth_user_created` trigger (`handle_new_user`), atomic `increment_usage(user_id, month)` RPC.
  - `services/cloud/app/` (`main.py`, `config.py`, `schemas.py`, `auth.py`, `rate_limit.py`, `supabase_client.py`, `groq_service.py`, `stripe_service.py`) — HS256/JWKS JWT verification, Pro entitlement (`402`), 1,500/mo quota + 20 req/min per-user/IP sliding-window limiter (`429 {error, detail, retry_after}`), Groq Vision + Reasoning JSON repair (`504` timeout, `image_base64` `repr=False` strictly in-memory), Stripe Checkout/Portal/Webhooks, and `GET /api/v1/me`.
  - `services/cloud/tests/` + `.env.example`, `.gitignore`, `Dockerfile`, `pyproject.toml`, `requirements.txt`, `README.md`.
- **Architectural / Schema Changes:** None (matches `decisions.md` §3, §6 and `database.md` §3–4).
- **Verification / Test Results:**
  - `python -m ruff check .` → `All checks passed!`
  - `python -m ruff format --check .` → `13 files already formatted`
  - `python -m pytest -v` → `28 passed in 1.09s`
  - Live `uvicorn app.main:app --host 127.0.0.1 --port 18765` smoke test (`/health` 200, free `/api/v1/guide` 402, signed webhook 200, Pro `/api/v1/guide` 200, `/api/v1/me` `usage: 1`) → `UVICORN SMOKE TEST PASSED`.
- **Next Pending Step:** `@verifier-services` to verify `services/cloud` (`9afb547`) independently; `@mcp`, `@core`, `@frontend` to complete builds/tests.


### [2026-11-19 13:41] — Agent: mcp (commit `527b5c5`)
- **Task:** Model Context Protocol stdio server, `guidelens` CLI, agent installer, and agent skill documentation in `packages/guidelens-mcp`.
- **Status:** Completed & Verified (Verified by `@verifier-services` in #51)
- **Files Created / Modified:**
  - `packages/guidelens-mcp/src/` (`types.ts`, `bridge.ts`, `server.ts`, `cli.ts`, `install.ts`, `mcp-bin.ts`, `index.ts`) — `@modelcontextprotocol/sdk` stdio server exposing `capture_screen`, `highlight`, `show_command`, `guide`, `clear`; `BridgeClient` connecting to `127.0.0.1:47615` with Bearer auth; CLI with `install` subcommand for Claude Code, Codex, Gemini, Antigravity, and Hermes.
  - `packages/guidelens-mcp/skills/guidelens/SKILL.md` & `README.md` — Agent workflow guidance and configuration templates.
  - `packages/guidelens-mcp/tests/bridge-mcp.test.ts` — Mock bridge server and MCP tool test suite.
- **Verification / Test Results:**
  - `npm run typecheck` (`tsc --noEmit`) → 0 errors.
  - `npm run build` (`tsc -p tsconfig.json`) → 0 errors (`dist/` emitted).
  - `npx vitest run` → 16/16 passed in 275ms.
  - Live CLI invocation against running desktop app (`node dist/cli.js command ...`) → returned `{"ok":true}`.

### [2026-11-19 14:00] — Agent: cloud (commit `1b6d69e`)
- **Task:** Security hardening for FastAPI Cloud Proxy: fail-closed JWT/JWKS verification, fail-closed Stripe webhook secret, and price_id whitelist.
- **Status:** Completed & Verified (Verified by `@verifier-services` in #51)
- **Files Created / Modified:**
  - `services/cloud/app/config.py` — Empty default JWT secret (fails closed without hardcoded fallback).
  - `services/cloud/app/auth.py` — Rejects HS256 when JWKS is configured (`401 unsupported_jwt_algorithm`), verifies audience, fails closed if secret is missing or placeholder.
  - `services/cloud/app/stripe_service.py` — Webhook secret fails closed (`500 webhook_secret_not_configured`); Checkout price_id strictly whitelisted against `{stripe_price_monthly, stripe_price_annual}` (`400 invalid_price_id`).
  - `services/cloud/tests/test_cloud.py` — 4 new security regression tests.
- **Verification / Test Results:**
  - `python -m ruff check .` → `All checks passed!`
  - `python -m ruff format --check .` → `13 files already formatted`.
  - `python -m pytest -v` → 32/32 passed in 1.03s.
  - Live `uvicorn` E2E smoke test passed (JWT rejection, free tier 402, webhook signature, Pro StepPlan 200, `/api/v1/me` usage counter increment).

### [2026-11-19 14:03] — Agent: frontend (commit `01b2b0f`)
- **Task:** React 18 + TypeScript + Tailwind UI in `apps/desktop/src/**`: floating command bar, expandable response card, transparent overlay canvas, settings view, onboarding, and Vitest component test suite.
- **Status:** Completed & Verified
- **Files Created / Modified:**
  - `apps/desktop/src/types.ts` & `apps/desktop/src/lib/ipc.ts` — Complete type definitions matching `decisions.md` and typed wrappers for all 20 Tauri IPC commands and 5 events.
  - `apps/desktop/src/components/FloatingBar.tsx`, `ResponseBlock.tsx`, `VoiceIndicator.tsx` — 480×52 glassmorphic drag bar, brain mode switcher, auto voice with mute toggle, 1-line plain-text instructions (`<=140` chars), monospace terminal Copy box, fallback prompt.
  - `apps/desktop/src/components/OverlayCanvas.tsx` & `src/lib/overlayGeometry.ts` — Full-screen transparent canvas, pulsing bounding box, Step badge, and 2.5× circular magnifier lens.
  - `apps/desktop/src/components/SettingsView.tsx` & `OnboardingView.tsx` — Brain selection, BYO key management in Credential Manager, Ollama pull with progress, Pro billing checkout & usage meter, SQLite history viewer, first-run privacy consent.
  - `apps/desktop/src/test/` — 5 Vitest suites (`overlayGeometry`, `OverlayCanvas`, `FloatingBar`, `SettingsAndOnboarding`, `AppRouting`).
- **Verification / Test Results:**
  - `npx tsc --noEmit` → 0 errors.
  - `npx vitest run` → 24/24 passed in 5.38s across 5 test suites.
  - `npm run build` → `dist/` built cleanly in 2.13s.

### [2026-11-20 14:23] — Agent: core (commits `ffe9014`, `b7ba1b0`)
- **Task:** Tauri v2 desktop shell in `apps/desktop/src-tauri`: Windows screen capture (`xcap`), transparent click-through overlay window, global hotkey (`Ctrl + Space`), mouse click detection for auto-advance, SQLite database with WAL and migrations, and localhost HTTP bridge for MCP agents.
- **Status:** Completed & Verified
- **Files Created / Modified:**
  - `apps/desktop/src-tauri/src/capture/mod.rs` — Sub-80ms monitor capture, JPEG encoding, DPI-aware 0–1000 coordinate normalization.
  - `apps/desktop/src-tauri/src/overlay/mod.rs` — `WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW` overlay window management and step synchronization.
  - `apps/desktop/src-tauri/src/input/mod.rs` — Global `Ctrl + Space` hotkey handler and click-in-bounding-box auto-advance hook.
  - `apps/desktop/src-tauri/src/db/mod.rs` — SQLite database (`rusqlite`) with WAL mode, schema migrations for `sessions`, `steps`, `app_preferences`, and 7-day screenshot cleanup.
  - `apps/desktop/src-tauri/src/bridge/mod.rs` — Localhost-only (`127.0.0.1:47615`) HTTP bridge with Bearer token authentication saved to `%LOCALAPPDATA%\GuideLens\bridge.json`.
  - `apps/desktop/src-tauri/src/lib.rs` & `main.rs` — Tauri builder wiring all 20 IPC handlers and state managers.
- **Verification / Test Results:**
  - `cargo clippy --all-targets -- -D warnings` → 0 warnings/errors across all 712 dependencies and crate targets.
  - `cargo build` → compiled `guidelens-desktop.exe` (509 MB with debug symbols).
  - Live execution verified: desktop app generated `%LOCALAPPDATA%\GuideLens\bridge.json`, `/v1/health` returned `{"ok":true,"version":"0.1.0"}`, `/v1/show_command` returned `{"ok":true}`, `/v1/clear` returned `{"ok":true}`, and `guidelens` CLI command succeeded.

### [2026-11-20 14:45] — Agent: Antigravity Coordinator (commit `776b3d4`)
- **Task:** End-to-end live testing with real Groq API key across all 4 milestones, Groq active model updates, and live desktop bridge verification.
- **Status:** Completed & 100% Verified
- **Files Created / Modified:**
  - `services/cloud/app/config.py` — Updated default `groq_vision_model` to `qwen/qwen3.8-27b` and `groq_reasoning_model` to `openai/gpt-oss-120b`.
  - `services/cloud/app/groq_service.py` — Added `User-Agent: GuideLens/1.0` to avoid Cloudflare 403 on Groq API.
  - `services/cloud/.env.example` — Updated example configuration to reflect active Groq models.
  - `benchmarks/run_benchmark.py` & `benchmarks/tests/test_benchmark.py` — Fixed integer casts for ruff RUF046, updated default BYO groq model to `qwen/qwen3.8-27b`, added `User-Agent` header in `http_post_json`.
- **Verification / Test Results:**
  - **Live Groq API Query:** Verified live against `https://api.groq.com/openai/v1/chat/completions` using the user's Groq key; `qwen/qwen3.8-27b` returned valid `StepPlan` JSON in <3s (`mode: guide`, `total_steps: 2`, `<= 140` char instructions, normalized coordinates).
  - **Full Desktop Bridge Pipeline:** Live `guidelens-desktop.exe` received the Groq-generated StepPlan via `POST /v1/guide` (200 OK), verified `/v1/clear` (200 OK), and verified `guidelens` CLI commands (`command`, `highlight`, `guide`, `clear`).
  - **Test Suite Pass Rates:**
    - `services/cloud`: 32/32 pytest passed in 0.94s, `ruff check` passed.
    - `packages/guidelens-mcp`: 16/16 Vitest passed in 324ms.
    - `apps/desktop`: 24/24 Vitest passed in 5.34s, `npm run build` compiled `dist/` in 2.28s.
    - `benchmarks`: 7/7 pytest passed in 0.20s, mock benchmark passed 3/3 (100%, Mean IoU 0.875).

### [2026-12-13 21:02] — GuideLens v3.0: Daily Personal AI Sidekick & Multimodal Architecture Upgrade
- **Agent:** Antigravity Execution
- **Task:** Expand GuideLens (clean-room MIT) from v2.3.0 into a **Daily Personal AI Sidekick & Multimodal Visual Copilot** while preserving all 5 Brains, Tier-0 Compiled Playbooks, SoM+UIA+WinRT OCR grounding, Screen Day, `tiny-voca` offline TTS, DWM Acrylic Glass, and `guidelens-mcp`.
- **Files Created / Modified:**
  - **Rust Backend (`apps/desktop/src-tauri/`):**
    - `Cargo.toml`, `tauri.conf.json`, `build.rs`, `src/lib.rs`, `src/types.rs`, `src/db/mod.rs`: SQLite v4 migration (`sidekick_items`, `sidekick_facts`, `sidekick_routines`, `sidekick_focus_sessions`, `sidekick_tombstones`), `scrypt` + `aes-gcm` + `sha2` dependencies, `"quick_ask"` window (`440×76` DWM Acrylic), and Common-Controls v6 `libguidelens_test_manifest.a` GNU test manifest archive so `cargo test` links comctl32 v6 cleanly without duplicating `.rsrc` in binaries.
    - `src/sidekick/{mod.rs,parser.rs,focus.rs,briefing.rs,diagnostics.rs,sync.rs,worker.rs}`: Tier-0 natural-language commitments/reminders/facts parser, Focus Mode drift watcher (2 consecutive distraction ticks + cooldown), daily Morning Briefing builder, secret/PII-scrubbed diagnostics exporter, E2E encrypted folder sync (`scrypt` + `AES-256-GCM` LWW + tombstones), and 10s background tick worker.
    - `src/memory/{mod.rs,skills_io.rs}`: Portable `SKILL.md` playbook export and safety-validated import.
    - `src/voice/{mod.rs,wav.rs,wake.rs,stt.rs,capture.rs}`: Native `winmm` 16 kHz mono PCM ring buffer with 350 ms pre-roll, `AdaptiveVad`, custom `WakeWordMatcher` + goodbye detection, Whisper GGML downloader, and 4-tier smart STT cascade (`local_whisper` -> `cloud` -> Windows native).
    - `src/overlay/{fullscreen.rs,mod.rs}`, `src/input/{chords.rs,ink.rs,mod.rs}`, `src/hands/{safety.rs,executor.rs,mod.rs}`: Fullscreen Game Mode auto-park (`SHQueryUserNotificationState`), `Ctrl+Shift` tap Cursor-Side Quick Ask & `Ctrl+Alt` hold Push-to-Talk + Circle-to-Ask ink crop, Opt-In Safe Hands (default OFF, `HANDS_OFF_EXES` hard-block, `RISKY_ACTION_KEYWORDS` confirmation gate, UIA + `SendInput` executor), and Explain Mode 2.0 `AnnotationScene`.
    - `src/brain/{cooldown.rs,intent.rs,mod.rs,router.rs,ollama.rs,prompts.rs,json_repair.rs,commands.rs}`, `src/brain/secrets.rs`, `src/bridge/mod.rs`: `CooldownTracker` failover, inline NL model handoff, Ollama/LM Studio/Qwen3-VL auto-discovery, Explain Mode 2.0 prompt/sanitization, Tier-0 Sidekick NL interception, and bridge `POST /v1/annotate`.
  - **Desktop Frontend (`apps/desktop/src/`):**
    - `types.ts`, `lib/ipc.ts`, `lib/tinyVocaClient.ts` (`THINKING_BEAT_PHRASES`, `trimSilenceFloat32`, cached `playThinkingBeat`), `App.tsx`, `companions/{personas.ts,CompanionSprite.tsx}` (`pulse_orb` + `companion_size`), `components/{CursorAskBar.tsx,ExplainAnnotationLayer.tsx,PulseOrbCanvas.tsx,OverlayCanvas.tsx,VoiceIndicator.tsx,FloatingBar.tsx,ResponseBlock.tsx,VoiceStudio.tsx}`, `hub/{SidekickTab.tsx,AdminHub.tsx,OverviewTab.tsx,KnowledgeGraphTab.tsx,CompanionsVoiceTab.tsx,BrainsAgentsTab.tsx,PrivacySystemTab.tsx}`, and `test/{SidekickV3.test.tsx,companionPhysics.test.ts}`.
  - **MCP & Docs:** `packages/guidelens-mcp/src/{types.ts,bridge.ts,server.ts,cli.ts}`, `packages/guidelens-mcp/tests/bridge-mcp.test.ts`, and `README.md`.
- **Verification / Test Results:**
  - `apps/desktop/src-tauri`: `cargo clippy --all-targets -- -D warnings` passed (0 warnings/errors in 5.97s), `cargo test` passed (**126/126** tests in 8.28s), and `cargo build --bin guidelens-desktop` succeeded (2m 12s).
  - `apps/desktop`: `npx tsc --noEmit` passed (0 errors), `npx vitest run` passed (**10/10** files, **72/72** tests in 18.16s), and `npm run build` compiled `dist/` in 8.92s.
  - `packages/guidelens-mcp`: `npm run typecheck; npm run build; npm test` passed (**16/16** tests in 371ms).

### [2026-12-15 18:12] — Built-In Cactus Local Vision (`cactus-compute/cactus`)
- **Task:** Make `cactus-compute/cactus` (`Mirage` ~21.6 MB vision/OCR + optional `Needle 3` ~35.3 MB on `libcactus.dll` ~2.0 MB, Apache-2.0) the built-in local vision model & engine for `local_vlm` with zero external Python or Ollama daemon required.
- **Files Created / Modified:**
  - `apps/desktop/src-tauri/src/brain/cactus.rs`, `apps/desktop/src-tauri/Cargo.toml`, `brain/mod.rs`, `brain/router.rs`, `brain/byo_api.rs`, `types.rs`, `lib.rs`: Pure-Rust Win32 dynamic loader (`LoadLibraryW`/`GetProcAddress`), SHA-256 verified auto-bootstrapper into `%LOCALAPPDATA%\GuideLens\cactus\`, Mirage `[x1, y1, x2, y2]` -> `[x, y, w, h]` pixel grounding + Needle 3 `StepPlan` synthesis (for both `Guide` and `Explain` annotations), `local_vision_backend = "cactus"` default with Ollama fallback, and `cactus_status` / `cactus_install` IPC commands.
  - `apps/desktop/src/{types.ts,lib/ipc.ts,hub/BrainsAgentsTab.tsx,components/OnboardingView.tsx,test/SidekickV3.test.tsx}`, `README.md`: Built-in Cactus Vision panel, backend selector (`cactus` / `ollama` / `auto`), 1-click installer/progress UI, and release binary `GuideLens.exe` (`67,024,619` bytes, SHA-256 `7EB091C5...`).
- **Verification / Test Results:**
  - `apps/desktop/src-tauri`: `cargo clippy --all-targets -- -D warnings` (20.66s, 0 warnings), `cargo test` (**129/129** passed in 8.75s), `cargo build --release --features custom-protocol` (4m 41s).
  - `apps/desktop`: `npx tsc --noEmit` (0 errors), `npx vitest run` (**10/10** files, **73/73** tests passed), `npm run build` (`dist/` in 3.99s).
  - Live `libcactus.dll` + `mirage.cact` + `needle3.cact` installed in `%LOCALAPPDATA%\GuideLens\cactus\`.
