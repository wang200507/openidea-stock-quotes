# Stock Quotes — an OpenIDEA plugin

[中文](README.md)

Watch a watchlist in an OpenIDEA tool window. Inspired by Leeks' watchlist, timed refresh and code/name/pinyin search, implemented as a WASM component plus a WebView panel following the OpenIDEA plugin specification.

![Panel preview](preview.png)

> The preview was captured by loading the real panel page in a browser with a live Tencent quote snapshot injected; it is not an in-IDE screenshot.

## Features

- Card and table views: cards carry an intraday range bar (low · previous close · last · high) plus expandable details; the table offers column presets, column toggles, drag-to-reorder headers and click-to-sort.
- Watchlist and holdings groups: a holding stores cost and size, so floating P&L and P&L percentage are derived; one click moves a symbol between groups and the order can be dragged and is persisted.
- Index bar: the Shanghai Composite, Shenzhen Component and ChiNext indices are fetched in the same batch as the watchlist, and the top bar shows the session state (trading, lunch break, closed).
- Stock search by symbol, Chinese name or pinyin initials via Tencent smartbox, with an in-panel dropdown; a plain symbol skips the search.
- Quote fields: last price, change, change percentage, previous close, open, high, low, volume, turnover, amplitude, turnover rate, volume ratio, average price, P/E, P/B, market cap and quote time.
- Hide mode (Alt+Shift+H): only the arrow and the change percentage remain; names and absolute prices can be masked separately, and the index bar and details collapse.
- Price alerts: crossing an absolute change-percentage threshold sends one IDE notification and marks the card.
- Settings panel: UI language, colour scheme (including a colour-blind safe one), list organisation, density, font size, decimals, detail level, status-bar content, refresh interval, refresh window (three-way) and sorting — all persisted in `host::storage`.
- Bilingual UI: the panel follows the IDE language (or can be pinned to Chinese / English in Settings); the marketplace title, description and change notes follow the IDE language through `locales/zh-CN.json`.
- Daily candlesticks and intraday charts through the "走势" button on a card.
- Markets: A-shares (`sh` / `sz` / `bj`), Hong Kong (`hk00700`) and US (`usAAPL`) listings; double-click opens the quote page on 10jqka.
- Keeps the last good snapshot on network failure, denied capability or malformed data, with an explicit footer/status-bar message.
- Direction is conveyed by both signed text (`+` / `-`) and color.

## Capabilities and data sources

The capabilities declared in `plugin.toml` and why each one is needed:

| Capability | Required | Purpose |
| --- | --- | --- |
| `storage` | yes | Persists the watchlist / holdings, cost and size, UI preferences, the last quote snapshot and alert state locally. Data is written only to the IDE's plugin storage and is never uploaded. |
| `net:qt.gtimg.cn` | no | Fetches real-time quotes for the watchlist and the three indices in one batch (`/q=` endpoint, GBK text). Requests carry stock symbols only — no account, cookie or identifying data. |
| `net:proxy.finance.qq.com` | no | Symbol search completion (smartbox) and daily K-line / intraday data (`/ifzqgtimg/...`). Requests carry only the search keyword or the symbol. |

- Both hosts are public Tencent Finance quote endpoints, not an official open platform; they may be rate-limited or change fields. Continuity and accuracy are not guaranteed, and the data is for viewing only — not investment advice.
- The network capabilities are optional: if denied, the plugin still opens and shows the stored snapshot, it just cannot refresh or search.
- The plugin requests no `process:`, file-system or clipboard capabilities, contains no telemetry, and sends nothing to third-party servers.

## Plugin specification mapping

| Item | Implementation |
| --- | --- |
| Manifest | Root `plugin.toml`, `engines.openidea = "^1.3"` |
| Component | `src/lib.rs`, `register_plugin!(StockPlugin, views)`, compiled to `dist/plugin.wasm` |
| Activation | `activation = ["on-view:watchlist"]`; commands contributed via `[[contributes.commands]]`, dispatched in `run_command` |
| View | `[[contributes.views]] header = "none"` plus `web = "web/quotes.html"`; the page draws its own top bar and talks to the component through `openidea.postMessage` |
| Status bar | `[[contributes.statusBar]]` plus `host::set_status_item` |
| Capabilities | `required = ["storage"]`, `optional = ["net:qt.gtimg.cn", "net:proxy.finance.qq.com"]` |
| Storage | `host::storage` is the source of truth; in-memory state is a cache only and is cleared with the plugin |

### Why these network capabilities are requested

| Capability | Purpose | If denied |
| --- | --- | --- |
| `net:qt.gtimg.cn` | Fetch public quotes in one batch request covering the whole watchlist | No fresh quotes; the last cached snapshot remains visible |
| `net:proxy.finance.qq.com` | Symbol / name / pinyin completion when adding a stock | Search by name is unavailable; a full symbol can still be entered directly |

`storage` holds the watchlist, latest quote snapshot and refresh interval. It does not touch project files, credentials, processes or the clipboard.

## Data integration

Quotes come from a public, unofficial Tencent endpoint. There is no SLA; this plugin is for personal viewing only and is not investment advice.

**Batch quotes** (verified on 2026-12-07):

```text
GET https://qt.gtimg.cn/q=sh600519,sz000001,hk00700,usAAPL
```

The response is GBK text with one statement per symbol, e.g. `v_sh600519="1~贵州茅台~600519~1529.50~...";`, fields separated by `~`. Field positions are market-dependent:

| Index | Meaning | A-shares | HK / US |
| --- | --- | --- | --- |
| 1 / 2 / 3 | name / symbol / last price | same | same |
| 4 / 5 | previous close / open | same | same |
| 6 | volume | lots | — |
| 30 | quote time | `yyyyMMddHHmmss` | `yyyy/MM/DD HH:MM:SS` |
| 31 / 32 | change / change percentage | same | same |
| 33 / 34 | high / low | same | same |
| 36 / 37 | volume / turnover | — / 万元 | shares / native currency |
| 38 / 39 / 43 | turnover rate / P/E TTM / amplitude | same | same |
| 45 | market cap (亿) | same | same |
| 46 / 47 / 48 / 49 / 51 | P/B / limit up / limit down / volume ratio / average price | valid | positions reused by other fields, not parsed |

The three indices (`sh000001`, `sz399001`, `sz399006`) join the same batch request and are split into `Snapshot::indices` after parsing, so they never appear in the watchlist.

GBK decoding uses `encoding_rs::GBK`. Missing fields, suspended symbols, `-` and malformed JSON degrade to `—` without overwriting the last successful snapshot.

**Symbol completion**:

```text
GET https://proxy.finance.qq.com/ifzqgtimg/appstock/smartbox/search/get?q=<urlencoded>
```

Reads `data.stock` entries `[market, code, name, pinyin, type]`, keeps only `GP-A` (A-shares) and `GP` (HK/US), and filters out ETFs, funds and indices. `push2.eastmoney.com`'s `clist/get?keyword=` silently ignores the keyword and is not used.

## Refresh design

OpenIDEA delivers `on-schedule` only while the plugin is inactive, so a visible panel cannot rely on it. Instead:

```text
component computes nextRefreshMs from Beijing time
    -> snapshot carries nextRefreshMs (milliseconds)
    -> WebView setTimeout fires postMessage({type:"refresh"})
    -> Views::handle -> sync::sync (2s throttle, 4s timeout, wrapped in begin_task)
    -> host::fetch (one batched HTTPS request: watchlist + indices)
    -> quote::parse_tencent
    -> persist snapshot via storage
    -> host::post_view_message(snapshot JSON)
    -> page redraws cards / table / index bar / footer
```

- The page sends `hello` on first open to trigger an initial fetch; manual refresh, commands and shortcuts pass `force=true` to bypass the 2-second throttle.
- Failure paths (non-200 HTTP, parse error, denied capability, cancellation) leave `quotes.v1` untouched and only update the error in `meta.v1`.
- There is a single timer and the component owns its rhythm rather than letting the page guess: the refresh interval (3-300s) while the A-share session is live; the milliseconds until the next opening bell during lunch, before the open, after the close and at weekends; the plain interval when the window is "all day"; `0` to stop the timer when "auto refresh" is off.
- The refresh window has three states: `auto` (default — all day when the watchlist holds HK / US symbols, session hours for A-shares only), `session` (always session hours) and `always` (all day). The component sends the resolved value plus its reason as `sessionPolicy`, and the settings panel renders a highlighted callout from it instead of guessing.
- Panel language: snapshots carry `locale` (the IDE language) and `prefs.lang` (`auto` / `zh` / `en`). The page holds its own catalog — static text via `data-i18n`, script text looked up by its Chinese literal — while the status bar, notifications and errors the component writes go through `text::is_zh()`, which also honours `prefs.lang` so the panel and the status bar never disagree.
- Nothing is fetched after the close; polling resumes by itself at the next opening bell. On a holiday the first payload still carries the previous trading day, so the component counts `stale_polls` in `meta.v1`, retries every 45 seconds twice, then backs off to five minutes instead of turning into a poll storm.
- A hidden WebView stops its timer and issues one refresh when it becomes visible again; the following snapshot re-arms the timer.
- Preferences arrive as `{type:"prefs", patch:{...}}`, are validated by the component and written back as a whole to `prefs.v1`; the `0.1.x` key that stored only the refresh interval is migrated on first load.

## Project structure

```text
openidea-stock-quotes/
├─ plugin.toml                  # manifest: identity, API, capabilities, commands, views, status bar
├─ Cargo.toml                   # cdylib, SDK pinned at tag v0.1.58 (API 1.20, matches IDE v0.1.58)
├─ LICENSE / README.md / README.en.md
├─ src/
│  ├─ lib.rs                    # Plugin + Views entry, message protocol, command dispatch, snapshots, alerts
│  ├─ model.rs                  # symbol normalization, quote model, groups, index list
│  ├─ prefs.rs                  # panel preferences, validation and persistence
│  ├─ market.rs                 # A-share session clock and market state
│  ├─ quote.rs                  # Tencent GBK quote parser
│  ├─ search.rs                 # smartbox completion and result filtering
│  ├─ state.rs                  # storage persistence and status text
│  ├─ text.rs                   # UI-language helpers for the text the component writes
│  ├─ sync.rs                   # batched fetch, throttling, fallback, tasks and publishing
│  └─ chart.rs                  # daily candlesticks and intraday series
├─ web/quotes.html               # single-file WebView panel (no external assets, own catalog)
├─ locales/zh-CN.json           # Chinese translations for the manifest text
├─ icons/                       # plugin icons (light/dark) and view icon
└─ preview.png                  # panel preview
```

## Build, debug and install

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.58 ide-host --bin openidea-plugin
rustup target add wasm32-wasip2
cargo test
openidea-plugin build          # produces dist/plugin.wasm and runs check
openidea-plugin link .         # links to the local IDE; reload to take effect
```

`check` validates the manifest, contributions, component API version and capabilities; the reported `plugin API` should be `1.20`. Run `Stock Quotes: Show Quotes Panel` from the command palette to open the view.

In **Settings › Plugins**, the linked plugin appears under "Linked for development" with a "Needs authorization" state. Select it, choose **View Permissions…** and allow. During development, run `openidea-plugin build` after code changes and click **Reload from disk** in the plugin details. When a marketplace copy of the same ID is installed, **the installed copy wins over the link**: uninstall it, or quit the IDE completely and reopen.

## Releasing

```sh
openidea-plugin build                                   # required: only this writes dist/plugin.wasm
OPENIDEA_PLUGIN_KEY=/path/to/publisher.key ./script/release.sh
```

`script/release.sh` builds, compares the hash of `dist/plugin.wasm` with `target/wasm32-wasip2/release/*.wasm`, and checks that the package carries both that binary and the declared view files. Any mismatch aborts before signing.

This guard exists because of a real incident:

- `pack` reads `dist/plugin.wasm`, while `cargo build --target wasm32-wasip2` only writes `target/`. Mixing them ships the **previous** component binary, with no visible warning in the CLI output.
- Both 0.2.2 and the first 0.2.3 went out with the 0.2.0 component that way, which showed up as "switching the UI language does nothing".
- Quick self-check: `grep -c sessionPolicy dist/plugin.wasm` — a zero means a stale binary.

The order is fixed: sign and pack → upload the GitHub release → update `publish/*.toml` → open the registry PR. **Never replace a release asset after its registry entry is merged** — the recorded hash breaks and a separate correction PR is required.

## Known boundaries

- The quote endpoint is public and unofficial; it may be rate-limited or change fields. Parsing is defensive, but continuity is not guaranteed.
- "Holdings" are locally entered cost and size used to estimate floating P&L. No brokerage account is connected, and there are no conditional orders or trading; charts are for viewing only and are not investment advice.
- Alerts only fire while the panel is running; the threshold state resets with the plugin instance, and a symbol notifies once per direction.
- The 3-second lower bound is enforced by the panel; frequent refreshes may hit source rate limits, so 10 seconds or more is recommended.
- Colours default to the Chinese market convention (red up, green down) and can be switched to the international scheme or a colour-blind safe one; signed text stays as a redundant cue. HK prices keep at least 3 decimals.
- The WebView has no local storage, and the host caches the page by URL: UI changes only load after renaming the page file or restarting the IDE.
