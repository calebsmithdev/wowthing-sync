# AGENTS.md — wowthing-sync

Desktop uploader for WoWthing collector data: **Tauri v2** (Rust) shell with a **Nuxt 4 / Vue 3 / Nuxt UI 4** frontend. OS work (filesystem, credentials, HTTP uploads, autostart, updater) lives in Rust `#[tauri::command]`s; Vue holds UI logic and reaches the backend through typed composables in `apps/desktop/src/composables/`.

## Layout

- `apps/desktop/` is the npm package (Nuxt source in `src/`, tests in `tests/`). Run npm as `npm run --prefix apps/desktop <script>`.
- `apps/desktop/src-tauri/` is the Rust crate; Cargo is a **root workspace** (`Cargo.lock` and `target/` at the repo root). Run Cargo from the root with `--locked`.
- `scripts/` holds the validation, CI, release and native-test harness scripts; most have a `*.test.mjs` contract test.
- Nuxt UI component docs: https://ui4.nuxt.com/llms.txt

## Reference docs

- [docs/architecture-notes.md](docs/architecture-notes.md): read the section for the area you change. It has the native command catalog, security and permission boundaries, test tiers and limits, and the per-issue design notes (#56, #57, #59, #67, #74, #75, #76).
- [docs/ci-validation.md](docs/ci-validation.md): CI tiers, the required check, signing secrets and the manual release checklist.
- [docs/dependency-review.md](docs/dependency-review.md): the latest dependency update review, including held-back packages and why.

## Guardrails

- **Never launch the normal production app or touch a real OS credential store, login item or user settings as a test.** Native tests use the compiled-in `smoke-test` / `integration-test` fixtures, which run against temp directories and a loopback server.
- Never return API keys to frontend state or write them to logs.
- New frontend capabilities need a documented reason. There are no frontend FS, shell, store, autostart or notification-mutation grants, and the opener scope is fixed URLs; keep it that way unless the task requires otherwise.
- Validate every IPC input in Rust; paths from the UI go through the held `cap-std` directory capability, never straight to OS APIs.
- Rust listeners on worker events must not block on main-thread APIs (queue with `run_on_main_thread`); see #74 in the architecture notes.
- Native smoke/integration drive the UI by visible text and `#folder-message` (`apps/desktop/tests/e2e/native-*.js`). Update them when you rename controls.
- The Cargo package version in `apps/desktop/src-tauri/Cargo.toml` is the only release version source.

## Local validation

Use `node scripts/validate.mjs` from the repo root. It runs the same commands as CI, scoped to what changed.

| Command | Runs |
| --- | --- |
| `node scripts/validate.mjs` | Quick, change-scoped checks against the default-branch merge base, the working tree and untracked files. **This is the pre-push hook.** |
| `… --fix` | `eslint --fix` (app + scripts) and `cargo fmt` first, then the same checks. |
| `… --full` | Adds browser e2e, native smoke and native integration (rust/frontend changes). **Run before opening a PR** and paste its summary into the PR's Validation section. |
| `… --all` / `--base <ref>` / `--dry-run` | Ignore change detection / compare to another ref / print the plan. |
| `… --staged` | ESLint and rustfmt on staged files only. **This is the pre-commit hook.** |

- It refuses to start while `apps/desktop/node_modules` is missing or out of date with `package-lock.json`: run `npm ci --prefix apps/desktop` first (a fresh worktree has no install).
- One run per checkout at a time (lock in `test-results/validate/.lock`). Wait for a run to finish instead of starting a second; runs share `.nuxt`, `.output` and `target`.
- Formatters and `generate` run first, then the Node and Cargo lanes run in parallel, then browser e2e and the native paths one at a time. If `generate` fails, Cargo and post steps are skipped: they cannot pass without the assets.
- A failing step prints its last 40 lines; full logs are in `test-results/validate/<step>.log`. Native fixture reports, including the last `FIXTURE_PHASE` reached on a timeout, are in `test-results/native-smoke/` and `test-results/native-integration/`.
- Change-area rules live in `scripts/validate.mjs` and are tested by `scripts/validate.test.mjs`. Docs-only changes run nothing; harness-script changes (smoke server, native smoke/integration, process runner, launchers, dev wrapper) also trigger the `--full` browser and native paths. With no merge base, every area is checked (with a warning); an unknown `--base` is an error.
- `--staged` checks the working-tree copy of staged files, so partial staging is not isolated.

**Formatting.** ESLint stylistic options live in `apps/desktop/eslint.style.mjs`, shared by the app and the repo scripts: 2-space indent, single quotes, no semicolons, `1tbs` braces, arrow parens only for block bodies. Dense one-line statements and dense Vue attribute layout are allowed on purpose. Rust uses default rustfmt. Fix with `npm run --prefix apps/desktop lint:fix` or `validate --fix`. Claude Code runs `scripts/format-edited.mjs` after every Edit/Write (`.claude/settings.json`); other agents rely on the git hooks.

**Hooks.** `npm ci --prefix apps/desktop` runs `scripts/install-hooks.mjs`, which sets `core.hooksPath=.githooks`. It skips CI, `WOWTHING_SKIP_HOOKS=1`, clones whose `core.hooksPath` points elsewhere and `.git/hooks` that already hold real hooks. Hooks skip with a message when `node` is not on PATH; `.gitattributes` keeps them LF. For a one-off bypass, use `--no-verify`.

**Desktop dev.** `npm run --prefix apps/desktop tauri:dev` (`scripts/tauri-dev.mjs`) gives each launch a fresh CSP nonce on a loopback-only port (3015 by default, `TAURI_DEV_PORT` to change). Use it instead of plain `tauri dev`, so the dev CSP and Vite/Nuxt nonces agree.

## Pitfalls

- Production CSP has no `unsafe-inline`/`unsafe-eval`. Nuxt UI's runtime palette is replaced by static `palette.css` (keep it aligned with `app.config.ts`). Keep `colorMode.disableTransition: false`: otherwise Nuxt UI injects an inline stylesheet that the CSP blocks. Rerun native smoke after UI changes to catch runtime CSS/script injection.
- Don't use `await using`; the explicit updater `try/finally` close is required for older system webviews. Keep the disposable polyfill and the ES2022 build target.
- The Tauri CLI exports `MACOSX_DEPLOYMENT_TARGET` from `bundle.macOS.minimumSystemVersion`, and `.cargo/config.toml` sets it for plain cargo. If the two differ, every cargo/`tauri build` alternation rebuilds ring, aws-lc and objc2. `scripts/build-env.test.mjs` keeps them equal.
- The direct `minisign-verify` version must match `tauri-plugin-updater`'s, because `updater_fixture.rs` matches its error type.
- Linux packaging runs on Ubuntu 22.04 (glibc 2.35). Don't raise that runner without changing the documented minimum distribution.
