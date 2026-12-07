# Stock Quotes 实时股票（OpenIDEA 插件）

[English](README.en.md)

在 OpenIDEA 右侧工具窗查看自选股行情。参考 Leeks 的自选股、定时刷新、代码/名称/拼音搜索思路，按 OpenIDEA 插件规范实现为 WASM 组件 + WebView 面板。

![面板预览](preview.png)

> 预览图为浏览器加载真实面板页面并注入腾讯行情快照的渲染结果，非 IDE 内截图。

## 功能

- 股票搜索：代码、中文名、拼音首字母联想（腾讯 smartbox 接口）。
- 基础行情：现价、涨跌额、涨跌幅、成交量、成交额、行情时间、抓取时钟。
- 市场范围：A 股（`sh`/`sz`/`bj`）、港股（`hk00700`）、美股（`usAAPL`）。
- 自选股增删与本地持久化；表头排序；双击/回车打开浏览器行情页。
- 面板内刷新间隔 3–300 秒可调（默认 10 秒），手动刷新与命令/快捷键并行。
- 网络失败、权限被拒、脏数据时保留上次快照并在页脚/状态栏明确提示。
- 涨跌同时用 `+/-` 文本与颜色表达（红涨绿跌），不依赖颜色单独传达信息。

## 插件规范对应

| 规范项 | 实现 |
| --- | --- |
| 清单 | 根目录 `plugin.toml`，`engines.openidea = "^1.3"` |
| 组件 | `src/lib.rs`，`register_plugin!(StockPlugin, views)`，编译到 `dist/plugin.wasm` |
| 入口 | `activation = ["on-view:watchlist"]`；命令由 `[[contributes.commands]]` 声明，`run_command` 分发 |
| 视图 | `[[contributes.views]] web = "web/index.html"`，页面通过 `openidea.postMessage` 与组件通信 |
| 状态栏 | `[[contributes.statusBar]]` + `host::set_status_item` |
| 能力 | `required = ["storage"]`，`optional = ["net:qt.gtimg.cn", "net:proxy.finance.qq.com"]` |
| 持久化 | `host::storage`，实例内存仅作缓存；卸载时随插件清除 |

### 为什么申请这些网络能力

| 能力 | 用途 | 拒绝后的影响 |
| --- | --- | --- |
| `net:qt.gtimg.cn` | 批量拉取公开行情报价（一次请求覆盖全部自选股） | 无法获取新行情，仅显示上次缓存 |
| `net:proxy.finance.qq.com` | 添加股票时的代码/名称/拼音联想搜索 | 仍可直接输入完整代码添加，但无法按名称搜索 |

`storage` 用于保存自选股、最新行情快照和刷新间隔，不涉及项目文件、凭据、进程或剪贴板。

## 数据接入设计

行情源为腾讯公开接口，非官方交易 API，不保证 SLA，仅用于个人查看，不构成投资建议。

**批量报价**（2026-12-07 实测可用）：

```text
GET https://qt.gtimg.cn/q=sh600519,sz000001,hk00700,usAAPL
```

响应为 GBK 文本，每条形如 `v_sh600519="1~贵州茅台~600519~1529.50~...";`，`~` 分隔字段。解析器按市场读取字段：

| 字段索引 | 含义 | A 股 | 港股/美股 |
| --- | --- | --- | --- |
| 1 / 2 / 3 | 名称 / 代码 / 现价 | 相同 | 相同 |
| 4 / 5 | 昨收 / 今开 | 相同 | 相同 |
| 6 | 成交量 | 手 | — |
| 30 | 行情时间 | `yyyyMMddHHmmss` | `yyyy/MM/DD HH:MM:SS` |
| 31 / 32 | 涨跌额 / 涨跌幅 | 相同 | 相同 |
| 33 / 34 | 最高 / 最低 | 相同 | 相同 |
| 36 / 37 | 成交量 / 成交额 | — / — | 股 / 原币种 |

GBK 解码使用 `encoding_rs::GBK`；缺字段、停牌、`-`、非法 JSON 一律降级为 `—`，不会覆盖上一次成功快照。

**联想搜索**：

```text
GET https://proxy.finance.qq.com/ifzqgtimg/appstock/smartbox/search/get?q=<urlencoded>
```

读取 `data.stock` 数组 `[market, code, name, pinyin, type]`，只保留 `GP-A`（A 股）与 `GP`（港/美），过滤 ETF/基金/指数。`push2.eastmoney.com` 的 `clist/get?keyword=` 会静默忽略 keyword，不用于搜索。

## 刷新设计

OpenIDEA 的 `on-schedule` 只在插件处于 Inactive 时投递；面板可见时不能依赖它周期刷新。因此采用：

```text
WebView setInterval (3–300s, 默认 10s)
    -> postMessage({type:"refresh"})
    -> Views::handle -> sync::sync (2s 节流, 4s 超时, begin_task 包裹)
    -> host::fetch (单批次 HTTPS 请求)
    -> quote::parse_tencent
    -> storage 写入快照
    -> host::post_view_message(snapshot JSON)
    -> 页面重绘表格 / 页脚时钟
```

- 首次打开由页面发 `hello` 触发一次取数；手动刷新、命令与快捷键使用 `force=true` 绕过 2 秒节流。
- 失败路径（HTTP 非 200、解析失败、权限拒绝、取消）不覆盖 `quotes.v1`，只更新 `meta.v1` 的错误信息。
- 页面内计时器在刷新间隔变更时重建；WebView 隐藏后宿主可能降频，恢复可见时会补一次刷新。

## 项目结构

```text
openidea-stock-quotes/
├─ plugin.toml                  # 清单：身份、API、能力、命令、视图、状态栏
├─ Cargo.toml                   # cdylib，SDK 固定 tag v0.1.58（API 1.20，匹配 IDE v0.1.58）
├─ LICENSE / README.md / README.en.md
├─ src/
│  ├─ lib.rs                    # Plugin + Views 入口、消息协议、命令分发、快照输出
│  ├─ model.rs                  # 代码规范化、行情模型、显示精度与时间格式
│  ├─ quote.rs                  # 腾讯行情 GBK 文本解析
│  ├─ search.rs                 # smartbox 联想搜索与结果过滤
│  ├─ state.rs                  # storage 持久化、状态栏文本、刷新间隔
│  └─ sync.rs                   # 批量拉取、节流、降级、任务与发布
├─ web/index.html               # 单文件 WebView 面板（无外部资源）
├─ icons/                       # 插件图标（明/暗）与侧边栏视图图标
├─ preview.png                  # 面板界面预览
└─ publish/                     # registry PR 用的 publisher / plugin 条目模板
```

## 构建、调试与安装

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.58 ide-host --bin openidea-plugin
rustup target add wasm32-wasip2
cargo test
openidea-plugin build          # 产出 dist/plugin.wasm，并执行 check
openidea-plugin link .         # 链接到本机 IDE，Reload 后生效
```

`check` 会校验清单、贡献点、组件 API 版本与能力；输出中的 `plugin API` 应为 `1.20`。命令面板运行 `Stock Quotes: 显示行情面板` 打开视图。

在 **设置 › 插件** 中，链接插件出现在「为开发而链接」分组下，状态为「需要授权」。选中后点「查看权限…」并允许；开发循环里改代码后执行 `openidea-plugin build`，再在插件详情点「从磁盘重新加载」。

## 发布到社区市场

1. 将仓库推到公开地址，并确认 `plugin.toml` 的 `homepage` 一致。
2. `openidea-plugin keygen wang200507.key`，私钥只留本地，绝不入库。
3. `openidea-plugin pack . --key wang200507.key --publisher wang200507`；发布者前缀必须与 `id` 的第一段一致。
4. 计算 `shasum -a 256 wang200507.stock-quotes-0.1.0.oiplugin`，上传签名包到 `v0.1.0` Release。
5. 按 `publish/` 下的模板向 `l0ng-ai/openidea-plugins` 提 PR：首次需加 `publishers/wang200507.toml`（填真实公钥），再加 `plugins/wang200507.stock-quotes.toml`（填真实 sha256）。
6. 后续版本在同一个 plugin 条目追加 `[[versions]]`，保留历史版本。

## 已知边界

- 行情接口为公开非官方接口，可能限流或改字段；字段解析已做容错，但无法保证不间断。
- 不提供 K 线、分时图、条件单、账户/持仓与下单；仅做行情查看。
- 刷新间隔下限 3 秒由面板控制；高频刷新可能触发数据源限流，建议 10 秒及以上。
- 颜色遵循 A 股习惯（红涨绿跌），同时保留 `+/-` 文本；港股/美股默认 2 位小数，港股价格按 3 位显示。
