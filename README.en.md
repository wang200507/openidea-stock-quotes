# Stock Quotes — an OpenIDEA plugin

[中文](README.md)

Watch a watchlist in an OpenIDEA tool window. Inspired by Leeks' watchlist, timed refresh and code/name/pinyin search, implemented as a WASM component plus a WebView panel following the OpenIDEA plugin specification.

![Panel preview](preview.png)

> The preview was captured by loading the real panel page in a browser with a live Tencent quote snapshot injected; it is not an in-IDE screenshot.

## Features

- Stock search by symbol, Chinese name or pinyin initials via Tencent smartbox.
- Core quote data: last price, change, change percentage, volume, turnover, quote time and fetch clock.
- Markets: A-shares (`sh` / `sz` / `bj`), Hong Kong (`hk00700`) and US (`usAAPL`) listings.
- Add/remove watchlist entries with local persistence; sortable columns; double-click or Enter opens the quote page in a browser.
- In-panel refresh interval from 3 to 300 seconds (10 by default), plus manual refresh and command/shortcut triggers.
- Keeps the last good snapshot on network failure, denied capability or malformed data, with an explicit footer/status-bar message.
- Direction is conveyed by both signed text (`+` / `-`) and color; Chinese market convention is used: red for up, green for down.

## Plugin specification mapping

| Item | Implementation |
| --- | --- |
| Manifest | Root `plugin.toml`, `engines.openidea = "^1.3"` |
| Component | `src/lib.rs`, `register_plugin!(StockPlugin, views)`, compiled to `dist/plugin.wasm` |
| Activation | `activation = ["on-view:watchlist"]`; commands contributed via `[[contributes.commands]]`, dispatched in `run_command` |
| View | `[[contributes.views]] web = "web/index.html"`; the page talks to the component through `openidea.postMessage` |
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
| 36 / 37 | volume / turnover | — / — | shares / native currency |

GBK decoding uses `encoding_rs::GBK`. Missing fields, suspended symbols, `-` and malformed JSON degrade to `—` without overwriting the last successful snapshot.

**Symbol completion**:

```text
GET https://proxy.finance.qq.com/ifzqgtimg/appstock/smartbox/search/get?q=<urlencoded>
```

Reads `data.stock` entries `[market, code, name, pinyin, type]`, keeps only `GP-A` (A-shares) and `GP` (HK/US), and filters out ETFs, funds and indices. `push2.eastmoney.com`'s `clist/get?keyword=` silently ignores the keyword and is not used.

## Refresh design

OpenIDEA delivers `on-schedule` only while the plugin is inactive, so a visible panel cannot rely on it. Instead:

```text
WebView setInterval (3-300s, default 10s)
    -> postMessage({type:"refresh"})
    -> Views::handle -> sync::sync (2s throttle, 4s timeout, wrapped in begin_task)
    -> host::fetch (one batched HTTPS request)
    -> quote::parse_tencent
    -> persist snapshot via storage
    -> host::post_view_message(snapshot JSON)
    -> page redraws table / footer clock
```

- The page sends `hello` on first open to trigger an initial fetch; manual refresh, commands and shortcuts pass `force=true` to bypass the 2-second throttle.
- Failure paths (non-200 HTTP, parse error, denied capability, cancellation) leave `quotes.v1` untouched and only update the error in `meta.v1`.
- The timer is rebuilt when the interval changes. The host may throttle a hidden WebView; a refresh is issued when the panel becomes visible again.

## Project structure

```text
openidea-stock-quotes/
├─ plugin.toml                  # manifest: identity, API, capabilities, commands, views, status bar
├─ Cargo.toml                   # cdylib, SDK pinned at tag v0.1.58 (API 1.20, matches IDE v0.1.58)
├─ LICENSE / README.md / README.en.md
├─ src/
│  ├─ lib.rs                    # Plugin + Views entry, message protocol, command dispatch, snapshots
│  ├─ model.rs                  # symbol normalization, quote model, display precision and time format
│  ├─ quote.rs                  # Tencent GBK quote parser
│  ├─ search.rs                 # smartbox completion and result filtering
│  ├─ state.rs                  # storage persistence, status text, refresh interval
│  └─ sync.rs                   # batched fetch, throttling, fallback, tasks and publishing
├─ web/index.html               # single-file WebView panel (no external assets)
├─ icons/                       # plugin icons (light/dark) and view icon
├─ preview.png                  # panel preview
└─ publish/                     # publisher / plugin entry templates for a registry PR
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

In **Settings › Plugins**, the linked plugin appears under "Linked for development" with a "Needs authorization" state. Select it, choose **View Permissions…** and allow. During development, run `openidea-plugin build` after code changes and click **Reload from disk** in the plugin details.

## Publishing to the community registry

1. Push the repository to a public URL and make sure `plugin.toml`'s `homepage` matches.
2. `openidea-plugin keygen wang200507.key`; keep the private key local and never commit it.
3. `openidea-plugin pack . --key wang200507.key --publisher wang200507`; the publisher prefix must equal the first segment of `id`.
4. Compute `shasum -a 256 wang200507.stock-quotes-0.1.0.oiplugin` and upload the signed package to the `v0.1.0` release.
5. Open a PR against `l0ng-ai/openidea-plugins` using the `publish/` templates: first add `publishers/wang200507.toml` with the real public key, then `plugins/wang200507.stock-quotes.toml` with the real sha256.
6. For later versions, append `[[versions]]` to the same plugin entry and keep the history.

## Known boundaries

- The quote endpoint is public and unofficial; it may be rate-limited or change fields. Parsing is defensive, but continuity is not guaranteed.
- No candlestick charts, time charts, conditional orders, account/holdings or trading — quotes only.
- The 3-second lower bound is enforced by the panel; frequent refreshes may hit source rate limits, so 10 seconds or more is recommended.
- Colors follow the Chinese market convention (red up, green down), with signed text as a redundant cue. HK prices use 3 decimals; other markets use 2.
