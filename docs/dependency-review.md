# Dependency review — 2026-12-12

Base: `origin/main` at `ce2f049`. Branch: `chore/deps-2026-12-12`, created in a
fresh worktree from fetched origin/main (the main checkout is bare). The tree was
clean before starting.

Node **22.22.3** and Rust **1.97.1** pins are unchanged, as is the declared crate
minimum of **1.94**. The highest MSRV among the updated crates is 1.85, and tauri, wry
and tao (unchanged) need 1.92. App version remains **1.1.3**. No production app or
real credential store was accessed. Upstream notes are facts from the linked sources.
Repo impact and suggestions are inferences from the inspected code.

## Direct dependency changes

This week has only patch and minor releases. No Cargo manifest bump was needed:
`cargo update` stays within the existing ranges, and
`cargo outdated --root-deps-only --workspace` lists only keyring 4.2.0 (held).

| Ecosystem | Dependency | Before → after |
| --- | --- | --- |
| Cargo (lock) | `chrono` | 0.4.45 → 0.4.46 |
| Cargo (lock) | `minisign-verify` | 0.3.0 → 0.3.2 |
| Cargo (lock) | `serde` / `serde_json` | 1.0.229 → 1.0.230 / 1.0.154 → 1.0.157 |
| npm | `@nuxt/ui` | 4.13.1 → 4.13.2 |
| npm | `postcss` | 8.5.34 → 8.5.35 |
| npm | `vue-router` | 5.6.1 → 5.7.1 |
| npm (dev) | `@iconify-json/lucide` | 1.2.164 → 1.2.165 |
| npm (dev) | `@playwright/test` | 1.65.2 → 1.66.0 |
| npm (dev) | `@stylistic/eslint-plugin` | 6.0.1 → 6.1.0 |
| npm (dev) | `@types/node` | 22.20.7 → 22.20.8 |
| npm (dev) | `eslint` | 10.16.0 → 10.17.0 |
| npm (dev) | `jsdom` | 31.0.1 → 31.2.0 |
| npm (dev) | `vue-tsc` | 3.4.0 → 3.4.1 |

Notable transitive changes:
- Rust networking/TLS: hyper 1.13.1, hyper-util 0.1.22, rustls 0.23.49, tokio 1.54.2,
  aws-lc-rs 1.20.0 / aws-lc-sys 0.48.0 (AWS-LC 5.16.0), system-configuration 0.8.0,
  socket2 0.6.7, mio 1.2.6.
- Rust platform: dbus-secret-service 4.2.1, mac-notification-sys 0.6.16.
- New Rust crates: zocket 0.2.1 (via zruntime 0.2.5 → zbus 6.6 → notify-rust) and
  windows-registry/result/strings 0.101 (via hyper-util 0.1.22). fs_extra was removed.
- npm: @volar/* 2.4.33, @vue/language-core 3.4.1, playwright-core 1.66.0,
  eslint-scope 9.1.3.

44 Cargo.lock packages and 24 npm lock entries changed. tauri 2.13.0, wry 0.58.2,
tao 0.38.0, every tauri-plugin-*, reqwest 0.13.5, keyring 3.6.3, notify 9.0.0,
cap-std 4.0.3, nuxt 4.7.1, vue 3.5.47 and vite 8.4.1 are unchanged, and the
Tauri-family crates are at their newest releases.

## Breaking changes

None of these affect the repo.

- **Playwright 1.66:**
  - `locator.waitForFunction()` now waits for a returned promise to settle.
  - Aria snapshots include `[required]`.
  - URL-scoped cookies use the RFC 6265 default path.

  The browser smoke (`apps/desktop/tests/e2e/smoke.spec.ts`) uses only
  `page.evaluate`: no `waitForFunction`, aria snapshots or cookies. The bundled
  Chromium is now 160 (headless shell). Run `npx playwright install chromium` after
  `npm ci`. [Release](https://github.com/microsoft/playwright/releases/tag/v1.66.0).
- **vue-router 5.7:** breaking changes only in the *experimental* router API (null
  query values, restore context, history entry key). The app uses the classic router
  through Nuxt. [5.7.0](https://github.com/vuejs/router/releases/tag/v5.7.0).
- **jsdom 31.1/31.2 behaviour changes:**
  - `window.screen` is a 1024×768 virtual screen.
  - `Secure` cookies from insecure origins are rejected.
  - New native `matchMedia`.

  No unit test stubs `matchMedia` or uses cookies. All 67 Vitest tests pass.
- **rustls 0.23.49:**
  - TLS 1.3 clients now send X25519MLKEM768 plus SECP384R1 key shares.
  - Implicit-provider `ClientConfig::builder()` is deprecated.

  The app has no direct rustls calls. TLS is configured through reqwest, and clippy
  `-D warnings` passes. [Release](https://github.com/rustls/rustls/releases/tag/v/0.23.49).
- **minisign-verify 0.3.2:** adds post-quantum (SLH-DSA) Minisign 2 signature
  verification. The public `Error` enum is unchanged, and both the app and
  tauri-plugin-updater 2.14.1 resolve to the same 0.3.2, as `updater_fixture.rs`
  requires. `signature-check` passes.
- **aws-lc-sys 0.48 build environment:**
  - `CC_<target>` now beats `HOST_CC`/`TARGET_CC`.
  - `AWS_LC_SYS_CFLAGS` replaces `CFLAGS` instead of being appended to it.

  CI sets none of these.
  [Release](https://github.com/aws/aws-lc-rs/releases/tag/v1.20.0).

## Recommended changes

- **chrono is formally unmaintained.** RUSTSEC-2026-0543 is still active with no
  patched version. The maintainer closed
  [chrono#1768](https://github.com/chronotope/chrono/issues/1768) and points users to
  jiff, which is already in the lock tree. The app uses chrono in one place:
  `chrono::DateTime::parse_from_rfc3339` at
  `apps/desktop/src-tauri/src/sync_service.rs:138`. Replace it with
  `jiff::Timestamp` in a small follow-up, keeping the RFC 3339 round-trip tests. That
  removes a direct dependency on an unmaintained crate.
- **Security hardening now included (no advisory ids):**
  - aws-lc 5.16 fixes undefined behaviour in the AES-128/192 key schedule and wipes
    HMAC/HKDF key copies.
  - serde_json 1.0.157 prevents a nested-`RawValue` stack overflow.
  - hyper 1.13.1 has HTTP/1 100-Continue and upgrade-cancellation fixes.
  - @nuxt/ui 4.13.2 ignores components that come from untrusted prose `items`. The app
    renders no markdown/prose.
- **ESLint deprecation notices** from @nuxt/eslint-config's `vue/*` wrappers (see the
  previous review) persist, and `lint` still exits 0. @stylistic 6.1.0 is a
  performance release. The 6.0.2 fixes to `indent`/`list-style` produced no new
  findings.

## Improvements / opportunities

| Package(s) | Upstream change | Suggestion for this repo |
| --- | --- | --- |
| Playwright 1.66 | `retries` rules that match error messages; per-project `webServer`; JUnit `addFileAttribute`/`fileRoot` | Retry only known-flaky browser startup errors in CI, and add file attributes to the uploaded JUnit report |
| jsdom 31.1 | Native `matchMedia`/`MediaQueryList` | Unit-test the OS light/dark appearance logic without hand-written mocks |
| hyper-util 0.1.22 | Windows wininet-format system proxy parsing fixed | Uploads behind Windows system proxies may now succeed where they failed; no change needed |
| mac-notification-sys 0.6.16 | Dismissal polling kept off the main thread | Lower risk of UI stalls around macOS notifications; no change needed |
| dbus-secret-service 4.2.1 | More reliable session opening | Fewer transient Linux keyring failures; no change needed |
| chrono → jiff | jiff is maintained and already in the tree | See Recommended changes |

## Held back

- **TypeScript 7.0.2:** keep 6.0.3. @volar/typescript 2.4.33 still peers on
  `typescript <7`. The vue-tsc v4 content-mapper path
  ([vuejs/language-tools#6170](https://github.com/vuejs/language-tools/pull/6170),
  still an open PR, `4.0.0-alpha`) supports only TypeScript 7.1+. typescript-eslint
  8.75 still peers on `typescript <6.1.0`. Not retried.
- **keyring 4.2.0:** keep exact 3.6.3. There is no new release (4.2.0 is still the
  latest). The 4.x `LazyLock<Result<()>>` store memoization still conflicts with
  retry-after-unlock in `apps/desktop/src-tauri/src/credentials.rs`.
- **@types/node 26.6.12:** keep 22.20.x to match the Node 22 pin.
- **tar 7.5.24 (transitive, via nitropack → @vercel/nft → @mapbox/node-pre-gyp
  2.0.3):** the advisories cover `<=8.0.1`, node-pre-gyp still requires `tar ^7.4.0`,
  and 7.5.24 is the latest 7.x. There is no in-range fix.

The final `npm outdated` lists only typescript and @types/node.

## Validation results

macOS ARM64, Node 22.22.3 / Rust 1.97.1, `node scripts/validate.mjs --full`
(change areas rust, frontend, release). 12 of 14 steps passed:

| Step | Result |
| --- | --- |
| eslint | PASS |
| rustfmt | PASS |
| generate | PASS |
| typecheck | PASS |
| vitest | PASS (67 tests) |
| release-metadata | PASS |
| clippy / clippy-integration | PASS |
| check-os-probe | PASS |
| cargo-test | PASS |
| signature-check | PASS |
| browser-e2e | PASS (Chromium 160) |
| native-smoke | **FAIL (environment)**: 45 s deadline, last `FIXTURE_PHASE ipc-ready` |
| native-integration | **FAIL (environment)**: 60 s deadline, last `FIXTURE_PHASE control:login-startup` |

**Cause of the native failures.** Unchanged `origin/main` (`ce2f049`) was run in a
temporary worktree after `npm ci`, with `npm run test:native` and
`npm run test:integration`. It timed out at the **same phases**: `ipc-ready` and
`control:login-startup`. This run was unattended, with no user activity and the
display idle, and the WKWebView fixture stalls after load. A similar local timeout is
recorded on 2026-10-08 in AGENTS.md. The failures are environmental, not caused by
these updates: no Tauri, wry or tao crate changed, and the frontend changes pass the
browser smoke. Hosted macOS, Windows and Linux native CI on the PR is the evidence for
these two steps.

## Audit

`node scripts/dependency-audit.mjs` (findings informational, exit 0):

- **RustSec:** 0 vulnerabilities (database `9af89d8d`, 1641 advisories). Warnings
  (unmaintained):
  - chrono 0.4.46 (RUSTSEC-2026-0543, a direct dependency; see Recommended changes).
  - zbus_names 3.0.0/4.3.5 (RUSTSEC-2026-0371), zvariant 4.2.0/5.15.1
    (RUSTSEC-2026-0370) and zvariant_derive 4.2.0/5.15.1 (RUSTSEC-2026-0372), all
    in the Linux keyring/notification stack.
- **npm (all):** 14 findings, **1 high / 13 moderate / 0 critical / 0 low**, unchanged
  from the previous review. Production graph: 10 (1 high / 9 moderate). Roots:
  - tar `<=8.0.1` (high; build-time via nitropack, no in-range fix, see Held back).
  - minimatch ([GHSA-g3hv-75wg-m249](https://github.com/advisories/GHSA-g3hv-75wg-m249),
    [GHSA-c859-jr93-m5j4](https://github.com/advisories/GHSA-c859-jr93-m5j4)) and
    glob, via archiver/readdir-glob and @vue/test-utils → js-beautify.

  nuxt, @nuxt/nitro-server, @nuxt/vite-builder and nitropack are flagged through
  those chains. The generated desktop SPA has no Node server, and no app call path
  passing attacker input to these build-time APIs was found. Forced fixes propose
  downgrades and were not applied.
- The separate `marketing/` lockfile is outside this update and was not audited here.

## Locked Rust version changes

<details><summary>44 Cargo.lock changes</summary>

- `aws-lc-rs` 1.19.0 -> 1.20.0
- `aws-lc-sys` 0.47.0 -> 0.48.0
- `block-buffer` 0.10.4, 0.12.1 -> 0.10.4, 0.12.2
- `cc` 1.13.0 -> 1.14.0
- `chrono` 0.4.45 -> 0.4.46
- `combine` 4.6.9 -> 4.6.10
- `cookie` 0.18.3 -> 0.18.4
- `cpufeatures` 0.2.17, 0.3.1 -> 0.2.17, 0.3.2
- `dbus-secret-service` 4.2.0 -> 4.2.1
- `find-msvc-tools` 0.1.17 -> 0.1.18
- `fs_extra` 1.3.0 ->
- `getrandom` 0.2.17, 0.3.4, 0.4.3 -> 0.2.17, 0.3.4, 0.4.4
- `hybrid-array` 0.4.15 -> 0.4.16
- `hyper` 1.13.0 -> 1.13.1
- `hyper-util` 0.1.21 -> 0.1.22
- `indexmap` 1.9.3, 2.14.2 -> 1.9.3, 2.15.0
- `jiff` 0.2.46, 1.1.0 -> 0.2.46, 1.1.1
- `jiff-core` 0.1.8, 1.1.0 -> 0.1.8, 1.1.1
- `jiff-static` 0.2.46, 1.1.0 -> 0.2.46, 1.1.1
- `mac-notification-sys` 0.6.15 -> 0.6.16
- `memchr` 2.8.3 -> 2.8.4
- `minisign-verify` 0.3.0 -> 0.3.2
- `mio` 1.2.5 -> 1.2.6
- `r-efi` 5.3.0, 6.0.0 -> 5.3.0, 7.2.0
- `rand` 0.8.8, 0.10.4 -> 0.8.8, 0.10.5
- `rustls` 0.23.48 -> 0.23.49
- `schannel` 0.1.30 -> 0.1.31
- `serde` 1.0.229 -> 1.0.230
- `serde_core` 1.0.229 -> 1.0.230
- `serde_derive` 1.0.229 -> 1.0.230
- `serde_json` 1.0.154 -> 1.0.157
- `simd_cesu8` 1.2.0 -> 1.2.1
- `siphasher` 1.0.4 -> 1.0.5
- `socket2` 0.6.5 -> 0.6.7
- `system-configuration` 0.7.0 -> 0.8.0
- `tokio` 1.54.1 -> 1.54.2
- `tracing-attributes` 0.1.31 -> 0.1.32
- `tracing-core` 0.1.36 -> 0.1.37
- `unicode-segmentation` 1.13.3 -> 1.14.0
- `windows-registry` 0.6.1 -> 0.6.1, 0.101.0
- `windows-result` 0.4.1 -> 0.4.1, 0.101.0
- `windows-strings` 0.5.1 -> 0.5.1, 0.101.0
- `zocket` -> 0.2.1
- `zruntime` 0.2.4 -> 0.2.5

</details>
