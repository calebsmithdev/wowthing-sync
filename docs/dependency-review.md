# Dependency review — 2026-12-05

Base: `origin/main` at `81a5fed`. Branch: `chore/deps-2026-12-05`, created in a
fresh worktree from fetched origin/main (the main checkout is bare). The tree was
clean before starting.

Node **22.22.3** and Rust **1.97.1** pins are unchanged. The crate minimum rises to
**1.94** (tauri-plugin-dialog 2.9.0 / tauri-plugin-fs 2.8.0); `rust-version` in
`apps/desktop/src-tauri/Cargo.toml:11` and `docs/architecture-notes.md:12` were
updated. Only the pinned toolchain was tested. App version remains **1.1.3**. No
production app or real credential store was accessed. Upstream notes below are facts
from linked sources; repo impact and suggestions are inferences from inspected code.

## Direct dependency changes

| Ecosystem | Dependency | Before → after |
| --- | --- | --- |
| Cargo | `tauri` | 2.12.5 → 2.13.0 |
| Cargo | `tauri-build` | 2.7.4 → 2.8.0 |
| Cargo | `tauri-plugin-dialog` | 2.8.4 → 2.9.0 |
| Cargo | `notify` | 8.2.2 → **9.0.0** (major) |
| npm | `@nuxt/ui` | 4.12.0 → 4.13.1 |
| npm | `@tauri-apps/api` | 2.12.4 → 2.13.0 |
| npm | `@tauri-apps/plugin-dialog` | 2.8.4 → 2.9.0 |
| npm | `autoprefixer` | 10.6.2 → 10.7.1 |
| npm | `nuxt` | 4.6.4 → 4.7.1 |
| npm | `postcss` | 8.5.33 → 8.5.34 |
| npm | `vue` | 3.5.45 → 3.5.47 |
| npm | `vue-router` | 5.5.1 → 5.6.1 |
| npm (dev) | `@iconify-json/lucide` | 1.2.154 → 1.2.164 |
| npm (dev) | `@playwright/test` | 1.65.1 → 1.65.2 |
| npm (dev) | `@stylistic/eslint-plugin` | 5.10.0 → **6.0.1** (major) |
| npm (dev) | `@tauri-apps/cli` | 2.12.4 → 2.13.0 |
| npm (dev) | `@types/node` | 22.20.5 → 22.20.7 |
| npm (dev) | `@vitejs/plugin-vue` | 6.0.11 → 6.1.1 |
| npm (dev) | `@vue/test-utils` | 2.5.1 → 2.6.0 |
| npm (dev) | `eslint` | 10.15.0 → 10.16.0 |
| npm (dev) | `globals` | 17.14.0 → 17.15.0 |
| npm (dev) | `vitest` | 5.1.0 → 5.1.2 |
| npm (dev) | `vue-tsc` | 3.3.14 → 3.4.0 |

Notable transitive changes: wry 0.57.2 → 0.58.2, tao 0.37.2 → 0.38.0, muda 0.20 →
0.22.2, tray-icon 0.25.1 → 0.27.0, tauri-runtime(-wry) 2.13.0, tauri-utils 2.11.0,
tauri-plugin-fs 2.7.1 → 2.8.0; Linux gtk-rs stack gtk 0.18 → 0.19, glib/gio/cairo
0.18 → 0.22, webkit2gtk 2.0.2 → 3.1.0, soup3 0.5 → 0.9, javascriptcore-rs 1.1 → 2.1;
hyper 1.12 → 1.13, h2 0.4.21, http 1.6; vite 8.3.5 → 8.4.1, rolldown 1.2.16 → 1.4.0
(vite pins its own 1.3.4), esbuild 0.27.7 → 0.28.2, nitropack 2.13.6 → 2.14.0,
@nuxtjs/color-mode 4.1.0 → 4.2.0. reqwest 0.13.5, keyring 3.6.3 and cap-std 4.0.3 are
unchanged. 155 Cargo.lock packages and 604 npm lock entries changed in total.

## Breaking changes

- **notify 8 → 9** (edition 2024, MSRV 1.91). `Config` is no longer `Copy`;
  `Error`/`ErrorKind` are non-exhaustive; `paths_mut` removed. The repo's uses
  (`RecommendedWatcher::new` at `apps/desktop/src-tauri/src/sync_service.rs:294`,
  `Config::default().with_follow_symlinks(false)`, `RecursiveMode::Recursive`,
  `relevant_event` at `sync_service.rs:323`) compile unchanged. Behaviour changes:
  event paths keep the watched path's representation; macOS FSEvents reports root
  rename/delete as `Remove`/`Modify(Name(From))` at the root (wakes the #59
  identity rescan sooner); Windows ReadDirectoryChangesW now delivers async read
  errors and overflow as error + rescan, and buffers grow to 64 KiB; Linux recursive
  inotify reports unwalkable subdirectories as errors while keeping the rest watched.
  Inference: newly surfaced errors mark the watcher unhealthy and fall back to
  one-second polling, the existing conservative path. Default event mask still
  includes access events, which `relevant_event` already drops.
  [Upgrade guide](https://github.com/notify-rs/notify/blob/main/docs/UPGRADING_V8_TO_V9.md),
  [CHANGELOG](https://github.com/notify-rs/notify/blob/main/notify/CHANGELOG.md).
- **@stylistic/eslint-plugin 5 → 6:** `customize()` replaces
  `array-bracket-spacing`/`object-curly-spacing` with the new `list-style` rule;
  `no-multi-spaces` exceptions default to empty; Node ^22.13. `list-style` flagged 18
  multi-line argument lists in 5 repository scripts (`scripts/ci-diagnostics.mjs`,
  `dependency-audit-policy.test.mjs`, `native-integration.mjs`,
  `process-runner.test.mjs`, `workflow-contracts.test.mjs`); `eslint --fix` applied
  them (formatting only). The app's `nuxt/stylistic` config
  (`apps/desktop/nuxt.config.ts:71`) still runs @nuxt/eslint-config 1.17.0's nested
  stylistic 5.10, so the app and scripts currently use different stylistic majors.
  [Upgrade guide](https://github.com/eslint-stylistic/eslint-stylistic/blob/main/docs/guide/upgrade.md).
- **Tauri 2.13 / wry 0.58 / tao 0.38 / muda 0.22 / tray-icon 0.27:** GTK type
  versions change; muda `MenuEvent::set_event_handler` takes `Option<Arc<..>>`;
  `linux-libxdo` becomes a no-op; macOS/Linux load `tauri://localhost/` with a trailing
  slash. The repo uses only Tauri's wrappers, does not enable libxdo, and CSP uses
  `'self'` (`apps/desktop/src-tauri/tauri.conf.json:74`); both native smoke layers pass.
  [tauri CHANGELOG](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/CHANGELOG.md).
- **Tauri bundler 2.11 (CLI 2.13) copies linuxdeploy tools into the bundle output.**
  The AppImage target now copies `linuxdeploy-*.AppImage` and `AppRun-*` into
  `target/<profile>/bundle/appimage/tools/`. Scripts that walked the bundle directory
  for `.AppImage` files found three instead of one: the Linux `test:packages` check
  failed in PR CI with "missing or unexpected packages" (`scripts/package-check.mjs`),
  `scripts/distribution-signatures.mjs` would have demanded `.sig` files for the tools
  in a release, and `scripts/updater-install.mjs` could pick a tool as the prior
  AppImage. All three now use `bundleOutputs()` (`scripts/package-check.mjs`), which
  skips `tools` directories; a script test covers it. `ARTIFACT_PATHS` from
  tauri-action (release-metadata, appimage-check) lists only real outputs.
  [Bundler change](https://github.com/tauri-apps/tauri/compare/tauri-bundler-v2.10.6...tauri-bundler-v2.11.0).
- **Linux system-library floors are not raised.** From the resolved `-sys` crate
  system-deps and enabled features: glib ≥ 2.70, gtk3 ≥ 3.24, webkit2gtk-4.1 ≥ 2.40,
  javascriptcore ≥ 2.38, libsoup ≥ 3.0 — the same levels main already required, all
  within Ubuntu 22.04 (with jammy-updates). AppImage glibc 2.35 still needs the hosted
  `appimage-check` evidence.
- **@vue/test-utils 2.6.0:** plain object/array props are no longer deeply reactive.
  No test mutates mounted props in place or uses `setProps`; 67 unit tests pass.
- **rolldown 1.3/1.4:** built-in plugins from another rolldown version throw
  `BUILTIN_PLUGIN_VERSION_MISMATCH`; vite 8.4.1 pins its own 1.3.4. `generate` passes.

## Recommended changes

- **Tauri bundler 2.11 (CLI 2.13) adds `pacman` to `"targets": "all"`**
  (`apps/desktop/src-tauri/tauri.conf.json:12`), and deb/rpm now always include a
  downloaded, hash-pinned GStreamer plugin (`libgsttauriasset.so`), which is only
  activated when `assetProtocol` is enabled (it is not here). Release Linux jobs will
  therefore build an extra pacman `.pkg.tar.gz` (ignored by
  `scripts/release-metadata.mjs:34` EXTENSIONS) and make an extra network fetch;
  deb/rpm gain an inert ELF outside the AppImage glibc audit. Recommend an explicit
  target list (`app`, `dmg`, `nsis`, `msi`, `deb`, `rpm`, `appimage`) in a follow-up
  and check the next hosted release run. Not changed here because it alters release
  output beyond a dependency refresh. [bundler CHANGELOG](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/CHANGELOG.md).
- **ESLint deprecation notices:** `npm run lint` prints three deprecations
  (`array-bracket-spacing`, `object-curly-spacing`, `object-property-newline` → use
  `list-style`) from @nuxt/eslint-config's `vue/*` wrapper rules, which now delegate to
  stylistic 6. Lint exits 0. Accept until @nuxt/eslint moves to stylistic 6, or turn
  those three `vue/*` rules off in `vueOverrides` (`apps/desktop/eslint.style.mjs`).
- **Security fixes now included:** esbuild 0.28.1 fixes
  [GHSA-g7r4-m6w7-qqqr](https://github.com/advisories/GHSA-g7r4-m6w7-qqqr) (no longer
  reported by npm audit); @nuxt/ui 4.12.1/4.12.2 fix GHSA-x9jw-j844-v24h (SSR markdown,
  not used here); Nuxt 4.7.0 stops passing untrusted error data to the error page;
  nitropack 2.14 restricts dev `/_vfs` to loopback; @vitejs/plugin-vue 6.1.1 checks
  `server.fs` before loading; glib 0.22 resolves RUSTSEC-2024-0429 (`VariantStrIter`).
  hyper/h2/http bring protocol hardening with no advisories.
- **@nuxtjs/color-mode 4.2.0** now injects its head script via Nuxt's renderer plugin.
  Production `index.html` keeps the same script structure (Tauri hashes it), and both
  `test:native` (production CSP) and `test:native:dev` (dev nonce) passed with
  `errors:[]`. Keep running both after UI framework updates.
- Vite 8.4 deprecates `css.devSourcemap` (not used here).

## Improvements / opportunities

| Package(s) | Upstream change | Suggestion for this repo |
| --- | --- | --- |
| Tauri 2.13 / tray-icon 0.27 | `linux-ksni` feature (StatusNotifierItem tray) delivers `TrayIconEvent::Click` and tooltips on Linux | The non-macOS left-click reveal in `apps/desktop/src-tauri/src/setup/system_tray_menu.rs:66` never fires with libappindicator; evaluate `linux-ksni` in a separate change with Linux CI evidence |
| Tauri 2.13 | `TrayIconBuilder::autosave_name`, `icon_templated` / `iconIsTemplate` | Stable macOS menu-bar position and a monochrome template icon |
| Tauri 2.13 | Window `browserAcceleratorKeys: false` | Disable F5/Ctrl+R/Ctrl+F/Ctrl+P in the Windows WebView2 production window |
| tauri 2.12.6 (included) | macOS `process::restart` no longer steals focus | Updater relaunch is less disruptive; no change needed |
| wry / tao / tray-icon | Linux WebKit process leak, macOS IPC/custom-protocol leaks, Windows tray-hover CPU timer and EventLoopProxy freeze fixed; Linux `set_theme(None)` follows the XDG portal | Better long-running tray behaviour and OS-appearance following, no code change |
| notify 9 | `Config::with_event_kinds(EventKindMask::CORE)` | Drop the scanner's own open/close events at the backend instead of in `relevant_event` (`sync_service.rs:323`) |
| @nuxt/ui 4.13 | `useToast().promise`, `UToggle`/`UToggleGroup`, optional `ui.eslint` Tailwind-class linter | The linter could flag raw colour classes that bypass the static `palette.css` tokens; Switch now stretches its thumb on press (Settings toggles at `apps/desktop/src/pages/settings.vue:65,76`) |
| Vite 8.4 | `server.fs.strict: 'extended'` | Could further harden the loopback dev server used by `scripts/tauri-dev.mjs` |
| Vue 3.5.47 | Transition stale-callback fixes | Benefits the page fade transition; no change |

## Held back

- **TypeScript 7.0.2:** keep 6.0.3. vue-tsc 3.4.0 still resolves
  `typescript/lib/tsc` through @volar/typescript 2.4.32 (`ERR_PACKAGE_PATH_NOT_EXPORTED`
  under TS 7); TS 7 support is planned for TS 7.1 content mappers
  ([vuejs/language-tools#6170](https://github.com/vuejs/language-tools/issues/6170)).
  typescript-estree (typescript-eslint 8.74) peers on `typescript <6.1.0`. Not retried.
- **keyring 4.2.0:** keep exact 3.6.3. Latest major unchanged since the previous
  review; 4.x memoizes store initialization in `LazyLock<Result<()>>`, conflicting with
  retry-after-unlock in `apps/desktop/src-tauri/src/credentials.rs`. Needs a separate
  migration with isolated recovery tests.
- **@types/node 26.6.11:** keep 22.20.7 to match the Node 22 pin.
- **tar 7.5.24 (transitive, via nitropack → @vercel/nft → @mapbox/node-pre-gyp):**
  advisories cover `<=8.0.1`; node-pre-gyp 2.0.3 requires `tar ^7.4.0` and 7.5.24 is
  the latest 7.x, so no in-range fix exists. `npm audit fix` changed nothing.

`cargo outdated --root-deps-only --workspace` (0.19.0) now runs; after the bumps it
lists only keyring 4.2.0. Final `npm outdated` lists only typescript and @types/node.

## Validation results

macOS ARM64, Node 22.22.3 / Rust 1.97.1, `node scripts/validate.mjs --full`
(15/15 passed; change areas rust, frontend, scripts, release):

| Step | Result |
| --- | --- |
| eslint | PASS (after `eslint --fix` for stylistic 6 `list-style`) |
| rustfmt | PASS |
| generate | PASS |
| typecheck | PASS |
| clippy / clippy-integration | PASS |
| vitest | PASS: 67 tests, 13 files |
| check-os-probe | PASS |
| script-tests | PASS: 47 passed, 3 skipped (Linux-only) |
| release-metadata | PASS |
| cargo-test | PASS: 90 passed, 1 intentionally ignored |
| signature-check | PASS |
| browser-e2e | PASS: 4 tests (matching Chromium) |
| native-smoke | PASS (WKWebView, production CSP) |
| native-integration | PASS (real worker, tray, updater fixture paths) |

Additionally `npm run test:native:dev` (isolated fixture, dev nonce) passed with
`errors:[]`. After raising `rust-version` to 1.94, change-scoped
`node scripts/validate.mjs` passed again. Windows, Linux (including the Ubuntu 22.04
AppImage glibc audit) and Intel macOS await hosted CI. No production app, real
credential store, autostart or notification state was touched.

## Audit

`node scripts/dependency-audit.mjs` (findings informational, exit 0):

- **RustSec:** 0 vulnerabilities (database `7720381b`, 1617 advisories). Warnings
  (unmaintained): chrono 0.4.45 (RUSTSEC-2026-0543, direct dependency;
  [chrono#1768](https://github.com/chronotope/chrono/issues/1768)), zbus_names
  3.0.0/4.3.5, zvariant 4.2.0/5.15.1, zvariant_derive 4.2.0/5.15.1 (Linux
  keyring/notification stack). The glib `VariantStrIter` unsoundness warning is gone
  with glib 0.22. Consider replacing chrono (the app only formats timestamps) in a
  separate change.
- **npm (all):** 14 findings: **1 high / 13 moderate / 0 critical / 0 low**
  (previous review: 25 = 18 moderate / 7 low). Production graph: 10 (1 high / 9
  moderate). Roots: tar `<=8.0.1` (high; build-time via nitropack → @vercel/nft →
  @mapbox/node-pre-gyp, no in-range fix — see Held back), minimatch/glob (via
  archiver/readdir-glob and @vue/test-utils → js-beautify), with nuxt,
  @nuxt/nitro-server, @nuxt/vite-builder and nitropack flagged through those chains.
  esbuild GHSA-g7r4-m6w7-qqqr is no longer reported. The generated desktop SPA has no
  Node server; no app call path passing attacker input to these build-time APIs was
  found. `npm audit fix` changed nothing; forced fixes propose downgrades and were not
  applied.
- The separate `marketing/` lockfile is outside this update and was not audited here.

## Locked Rust version changes

<details><summary>155 Cargo.lock changes</summary>

- `android_system_properties` 0.1.6 -> 0.1.7
- `anyhow` 1.0.104 -> 1.0.105
- `async-process` 2.5.0 -> 2.6.0
- `async-signal` 0.2.14 -> 0.2.15
- `async-task` 4.7.1 -> 4.8.0
- `atk` 0.18.2 -> 0.19.0
- `atk-sys` 0.18.2 -> 0.19.0
- `auto-launch` 0.6.0 -> 0.6.1
- `bit-set` 0.11.1, 0.8.0 -> 0.11.1
- `bit-vec` 0.10.2, 0.8.0 -> 0.10.2
- `bitflags` 1.3.2, 2.13.2 -> 2.13.2
- `block-buffer` 0.10.4 -> 0.10.4, 0.12.1
- `brotli` 9.1.1 -> 9.1.5
- `brotli-decompressor` 6.3.1 -> 6.4.2
- `byteorder` 1.5.0 -> 1.5.1
- `bytes` 1.12.1 -> 1.12.2
- `cairo-rs` 0.18.5 -> 0.22.11
- `cairo-sys-rs` 0.18.2 -> 0.22.9
- `cargo-platform` 0.1.9 -> 0.3.3
- `cargo_metadata` 0.19.2 -> 0.23.1
- `cc` 1.11.2 -> 1.13.0
- `cfg-expr` 0.15.8 -> 0.20.11
- `const-oid` -> 0.10.3
- `constant_time_eq` 0.6.1 -> 0.6.2
- `cookie` 0.18.2 -> 0.18.3
- `crc32fast` 1.5.5 -> 1.5.6
- `crypto-common` 0.1.7 -> 0.1.7, 0.2.2
- `cssparser` 0.37.0, 0.38.0 -> 0.38.0
- `dbus-secret-service` 4.1.0 -> 4.2.0
- `digest` 0.10.7 -> 0.10.7, 0.11.3
- `dom_query` 0.28.0, 0.29.0 -> 0.30.0
- `filetime` 0.2.29 -> 0.2.30
- `find-msvc-tools` 0.1.15 -> 0.1.17
- `form_urlencoded` 1.2.2 -> 1.2.3
- `fs-set-times` 0.20.3 -> 0.20.4
- `futures-lite` 2.6.1 -> 2.7.0
- `gdk` 0.18.2 -> 0.19.0
- `gdk-pixbuf` 0.18.5 -> 0.22.11
- `gdk-pixbuf-sys` 0.18.0 -> 0.22.9
- `gdk-sys` 0.18.2 -> 0.19.0
- `gdkwayland-sys` 0.18.2 -> 0.19.0
- `gdkx11` 0.18.2 -> 0.19.0
- `gdkx11-sys` 0.18.2 -> 0.19.0
- `gio` 0.18.4 -> 0.22.11
- `gio-sys` 0.18.1 -> 0.22.11
- `glib` 0.18.5 -> 0.22.11
- `glib-macros` 0.18.5 -> 0.22.11
- `glib-sys` 0.18.1 -> 0.22.11
- `gobject-sys` 0.18.0 -> 0.22.9
- `gtk` 0.18.2 -> 0.19.0
- `gtk-sys` 0.18.2 -> 0.19.0
- `gtk3-macros` 0.18.2 -> 0.19.0
- `h2` 0.4.20 -> 0.4.21
- `hashbrown` 0.12.3, 0.17.1 -> 0.12.3, 0.17.2
- `heck` 0.4.1, 0.5.0 -> 0.5.0
- `html5ever` 0.39.0, 0.40.1 -> 0.40.1
- `http` 1.5.0 -> 1.6.0
- `hybrid-array` -> 0.4.15
- `hyper` 1.12.0 -> 1.13.0
- `io-extras` 0.19.0 -> 0.19.1
- `io-lifetimes` 2.0.4, 3.0.1 -> 2.0.4, 3.0.2
- `ipnet` 2.12.2 -> 2.12.3
- `javascriptcore-rs` 1.1.2 -> 2.1.0
- `javascriptcore-rs-sys` 1.1.1 -> 2.1.0
- `jiff` 0.2.43 -> 0.2.46, 1.1.0
- `jiff-core` 0.1.5 -> 0.1.8, 1.1.0
- `jiff-static` 0.2.43 -> 0.2.46, 1.1.0
- `jiff-tzdb` 0.1.9 -> 0.1.10, 1.0.0
- `jiff-tzdb-platform` 0.1.3 -> 0.1.3, 1.0.0
- `json-patch` 4.2.0 -> 5.0.0
- `jsonptr` 0.7.1 -> 0.8.2
- `libappindicator` 0.9.0 -> 0.10.0
- `libappindicator-sys` 0.9.0 -> 0.10.0
- `libloading` 0.7.4 -> 0.9.1
- `markup5ever` 0.39.0, 0.40.0 -> 0.40.0
- `muda` 0.20.0 -> 0.22.2
- `nix` 0.29.0, 0.31.3 -> 0.29.0, 0.31.4, 0.32.0
- `notify` 8.2.2 -> 9.0.0
- `notify-types` 2.3.0 -> 2.3.1
- `objc2-uniform-type-identifiers` -> 0.3.2
- `pango` 0.18.3 -> 0.22.9
- `pango-sys` 0.18.0 -> 0.22.11
- `phf` 0.13.1, 0.14.0 -> 0.14.0
- `phf_codegen` 0.13.1, 0.14.0 -> 0.14.0
- `phf_generator` 0.13.1, 0.14.0 -> 0.14.0
- `phf_macros` 0.13.1, 0.14.0 -> 0.14.0
- `phf_shared` 0.13.1, 0.14.0 -> 0.14.0
- `pin-project-lite` 0.2.17 -> 0.2.19
- `plist` 1.10.3 -> 1.10.5
- `polling` 3.11.0 -> 3.12.0
- `proc-macro-crate` 1.3.1, 2.0.2, 3.5.0 -> 3.5.0
- `proc-macro-error` 1.0.4 ->
- `proc-macro-error-attr` 1.0.4 ->
- `rand` 0.10.3, 0.8.8 -> 0.10.4, 0.8.8
- `rand_pcg` 0.10.2 -> 0.10.3
- `regex` 1.13.1 -> 1.13.2
- `regex-automata` 0.4.18 -> 0.4.19
- `regex-syntax` 0.8.11 -> 0.8.12
- `rfd` 0.17.2 -> 0.18.0
- `rustc-hash` 2.1.3 -> 2.1.4
- `rustls` 0.23.46 -> 0.23.48
- `selectors` 0.38.0, 0.41.0 -> 0.41.0
- `serde_spanned` 0.6.9, 1.1.3 -> 1.1.3
- `serde_with` 3.24.0 -> 3.25.0
- `serde_with_macros` 3.24.0 -> 3.25.0
- `servo_arc` 0.4.3, 0.5.0 -> 0.5.0
- `sha2` 0.10.9 -> 0.10.9, 0.11.3
- `signal-hook-registry` 1.4.8 -> 1.4.9
- `smallvec` 1.16.5 -> 1.16.6
- `soup3` 0.5.0 -> 0.9.0
- `soup3-sys` 0.5.0 -> 0.9.0
- `string_cache` 0.11.0, 0.9.0 -> 0.11.0
- `string_cache_codegen` 0.11.2, 0.6.1 -> 0.11.2
- `syn` 1.0.109, 2.0.119, 3.0.10 -> 2.0.119, 3.0.10
- `sync_wrapper` 1.0.2 -> 1.0.3
- `system-deps` 6.2.2 -> 7.0.8, 9.0.1
- `tao` 0.37.2 -> 0.38.0
- `target-lexicon` 0.12.16 -> 0.13.5
- `tauri` 2.12.5 -> 2.13.0
- `tauri-build` 2.7.4 -> 2.8.0
- `tauri-codegen` 2.7.4 -> 2.8.0
- `tauri-macros` 2.7.4 -> 2.8.0
- `tauri-plugin` 2.7.2 -> 2.8.0
- `tauri-plugin-dialog` 2.8.4 -> 2.9.0
- `tauri-plugin-fs` 2.7.1 -> 2.8.0
- `tauri-runtime` 2.12.2 -> 2.13.0
- `tauri-runtime-wry` 2.12.3 -> 2.13.0
- `tauri-utils` 2.10.2 -> 2.11.0
- `toml` 0.8.2, 1.2.1+spec-1.1.0 -> 1.2.3+spec-1.1.0
- `toml_datetime` 0.6.3, 1.1.3+spec-1.1.0 -> 1.1.3+spec-1.1.0
- `toml_edit` 0.19.15, 0.20.2, 0.25.19+spec-1.1.0 -> 0.25.21+spec-1.1.0
- `toml_parser` 1.1.5+spec-1.1.0 -> 1.1.7+spec-1.1.0
- `tray-icon` 0.25.1 -> 0.27.0
- `url` 2.5.8 -> 2.5.9
- `uuid` 1.29.2 -> 1.29.3
- `walkdir` 2.5.0 -> 2.5.1
- `web_atoms` 0.2.6, 0.3.0 -> 0.3.0
- `webkit2gtk` 2.0.2 -> 3.1.0
- `webkit2gtk-sys` 2.0.2 -> 3.1.0
- `windows-link` 0.2.1 -> 0.101.0, 0.2.1
- `windows-sys` 0.45.0, 0.52.0, 0.59.0, 0.60.2, 0.61.2 -> 0.101.0, 0.45.0, 0.52.0, 0.59.0, 0.60.2, 0.61.2
- `winnow` 0.5.40, 1.0.5 -> 1.0.5
- `winx` 0.36.4 -> 0.36.5
- `wry` 0.57.2 -> 0.58.2
- `xxhash-rust` -> 0.8.21
- `zbus` 4.4.0, 5.19.0, 6.3.0 -> 4.4.0, 5.19.0, 6.6.0
- `zbus_macros` 4.4.0, 5.19.0, 6.3.0 -> 4.4.0, 5.19.0, 6.6.0
- `zbus_utils` 6.1.0 -> 6.2.0
- `zcheapstr` 1.2.0 -> 1.4.0
- `zerocopy` 0.8.63 -> 0.8.66
- `zerocopy-derive` 0.8.63 -> 0.8.66
- `zeroize` 1.9.1 -> 1.9.2
- `zip` 9.5.1 -> 9.9.0
- `zlib-rs` 0.6.8 -> 0.6.9
- `zruntime` 0.2.3 -> 0.2.4

</details>
