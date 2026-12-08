# Stock Quotes 实时股票（OpenIDEA 插件）

[English](README.en.md)

在 OpenIDEA 右侧工具窗查看自选股行情。参考 Leeks 的自选股、定时刷新、代码/名称/拼音搜索思路，按 OpenIDEA 插件规范实现为 WASM 组件 + WebView 面板。

![面板预览](preview.png)

> 预览图为浏览器加载真实面板页面并注入腾讯行情快照的渲染结果，非 IDE 内截图。

## 功能

- 卡片 / 表格双视图：卡片带日内区间条（最低 · 昨收 · 现价 · 最高）与展开明细，表格支持列预设、勾选列、拖拽调列与点击排序。
- 自选 / 持仓分组：持仓可记录成本价与数量，自动算浮动盈亏与盈亏比例；卡片上可一键互转，列表顺序可拖动并持久化。
- 大盘指数条：上证指数、深证成指、创业板指与自选股同批拉取，顶栏显示交易中 / 午间休市 / 已休市等市场状态。
- 股票搜索：代码、中文名、拼音首字母联想（腾讯 smartbox 接口），面板内下拉选择；直接输入代码可跳过搜索。
- 行情字段：现价、涨跌额、涨跌幅、昨收、今开、最高、最低、成交量、成交额、振幅、换手率、量比、均价、市盈率、市净率、总市值、行情时间。
- 隐藏模式（Alt+Shift+H）：只保留箭头与涨跌幅，可分别遮蔽名称与绝对价格，指数条与明细一并收起。
- 涨跌提醒：绝对涨跌幅达到阈值时推送一次 IDE 通知，并在卡片左侧标出。
- 设置面板：界面语言、涨跌配色（含色盲友好）、列表组织、密度、字号、小数位、明细级别、状态栏内容、刷新间隔、刷新时段（三档）、排序方式，均持久化在 `host::storage`。
- 中英双语：面板跟随 IDE 语言（也可在设置里手动锁定中文 / English）；插件详情页的标题、说明与更新日志通过 `locales/zh-CN.json` 跟随 IDE 语言切换。
- K 线与分时：卡片「走势」按钮打开弹窗，可切换日 K 与分时。
- 市场范围：A 股（`sh`/`sz`/`bj`）、港股（`hk00700`）、美股（`usAAPL`）；双击卡片或行在同花顺打开行情页。
- 网络失败、权限被拒、脏数据时保留上次快照并在页脚/状态栏明确提示。
- 涨跌同时用 `+/-` 文本与颜色表达，不依赖颜色单独传达信息。

## 权限与数据来源

插件在 `plugin.toml` 中声明的能力及用途：

| 能力 | 必需 | 用途 |
| --- | --- | --- |
| `storage` | 是 | 在本机保存自选 / 持仓列表、成本与数量、界面偏好、上次行情快照与提醒状态。数据只写入 IDE 的插件存储，不上传任何服务器。 |
| `net:qt.gtimg.cn` | 否 | 批量拉取自选股与三大指数的实时行情（`/q=` 接口，GBK 文本）。请求只携带股票代码，不带账号、Cookie 或任何身份信息。 |
| `net:proxy.finance.qq.com` | 否 | 股票搜索联想（smartbox）与 K 线 / 分时数据（`/ifzqgtimg/...`）。请求只携带查询关键词或股票代码。 |

- 两个网络域名都是腾讯财经的公开行情接口，非官方开放平台，可能限流或调整字段；插件不保证行情的连续性与准确性，数据仅供查看，不构成投资建议。
- 网络能力是可选的：拒绝授权后插件仍可打开并显示已保存的快照，只是无法刷新与搜索。
- 插件不申请 `process:`、文件系统、剪贴板等高风险能力，不含遥测，不向第三方服务器发送任何数据。

## 插件规范对应

| 规范项 | 实现 |
| --- | --- |
| 清单 | 根目录 `plugin.toml`，`engines.openidea = "^1.3"` |
| 组件 | `src/lib.rs`，`register_plugin!(StockPlugin, views)`，编译到 `dist/plugin.wasm` |
| 入口 | `activation = ["on-view:watchlist"]`；命令由 `[[contributes.commands]]` 声明，`run_command` 分发 |
| 视图 | `[[contributes.views]] header = "none"` + `web = "web/quotes.html"`，页面自绘顶栏，通过 `openidea.postMessage` 与组件通信 |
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
| 36 / 37 | 成交量 / 成交额 | — / 万元 | 股 / 原币种 |
| 38 / 39 / 43 | 换手率 / 市盈率TTM / 振幅 | 相同 | 相同 |
| 45 | 总市值（亿） | 相同 | 相同 |
| 46 / 47 / 48 / 49 / 51 | 市净率 / 涨停 / 跌停 / 量比 / 均价 | 有效 | 位置被其他字段占用，不解析 |

三个指数（`sh000001`、`sz399001`、`sz399006`）与自选股拼在同一个批量请求里，解析后按代码分流到 `Snapshot::indices`，不进入自选列表。

GBK 解码使用 `encoding_rs::GBK`；缺字段、停牌、`-`、非法 JSON 一律降级为 `—`，不会覆盖上一次成功快照。

**联想搜索**：

```text
GET https://proxy.finance.qq.com/ifzqgtimg/appstock/smartbox/search/get?q=<urlencoded>
```

读取 `data.stock` 数组 `[market, code, name, pinyin, type]`，只保留 `GP-A`（A 股）与 `GP`（港/美），过滤 ETF/基金/指数。`push2.eastmoney.com` 的 `clist/get?keyword=` 会静默忽略 keyword，不用于搜索。

## 刷新设计

OpenIDEA 的 `on-schedule` 只在插件处于 Inactive 时投递；面板可见时不能依赖它周期刷新。因此采用：

```text
组件按北京时间算出 nextRefreshMs
    -> 快照带 nextRefreshMs（毫秒）
    -> WebView setTimeout 定时 postMessage({type:"refresh"})
    -> Views::handle -> sync::sync (2s 节流, 4s 超时, begin_task 包裹)
    -> host::fetch (单批次 HTTPS 请求：自选股 + 指数)
    -> quote::parse_tencent
    -> storage 写入快照
    -> host::post_view_message(snapshot JSON)
    -> 页面重绘卡片 / 表格 / 指数条 / 页脚
```

- 首次打开由页面发 `hello` 触发一次取数；手动刷新、命令与快捷键使用 `force=true` 绕过 2 秒节流。
- 失败路径（HTTP 非 200、解析失败、权限拒绝、取消）不覆盖 `quotes.v1`，只更新 `meta.v1` 的错误信息。
- 定时器只有一根，节奏由组件决定，不由页面猜：交易中写回刷新间隔（3–300s）；午休、未开盘、收盘、周末写回到下一个开盘时间的毫秒数；「刷新时段」选全天则一直按间隔轮询，关闭「自动刷新」写回 `0` 让页面停表。
- 「刷新时段」三档：`auto`（默认，自选股含港股 / 美股则全天，纯 A 股则只走交易时段）、`session`（强制只走 A 股时段）、`always`（全天）。组件把**生效值**与判定依据（`sessionPolicy`）一并写进快照，设置面板据此显示高亮提示，页面不自己推断。
- 面板语言：快照带 `locale`（IDE 语言）与 `prefs.lang`（`auto` / `zh` / `en`）。页面自带中英目录，静态文本用 `data-i18n`，脚本文案以中文原文为 key 查表；组件内部的状态栏、通知与错误文案由 `text::is_zh()` 决定，并跟随 `prefs.lang` 覆盖 IDE 语言，避免出现「页面英文、状态栏中文」。
- 收盘后不再请求行情接口，到下一个开盘时间自动恢复。节假日首次请求拿到的仍是上一交易日数据，组件按 `meta.v1` 的 `stale_polls` 计数先每 45 秒重试两次，随后退避为 5 分钟，避免变成轮询风暴。
- WebView 隐藏时页面主动停表；恢复可见时补一次刷新，随后的快照重新装表。
- 偏好设置由页面发 `{type:"prefs", patch:{...}}`，组件校验后整体写回 `prefs.v1`；`0.1.x` 只存过刷新间隔的旧键值会在首次加载时迁移。

## 项目结构

```text
openidea-stock-quotes/
├─ plugin.toml                  # 清单：身份、API、能力、命令、视图、状态栏
├─ Cargo.toml                   # cdylib，SDK 固定 tag v0.1.58（API 1.20，匹配 IDE v0.1.58）
├─ LICENSE / README.md / README.en.md
├─ src/
│  ├─ lib.rs                    # Plugin + Views 入口、消息协议、命令分发、快照输出、涨跌提醒
│  ├─ model.rs                  # 代码规范化、行情模型、分组、指数清单
│  ├─ prefs.rs                  # 面板偏好设置、校验与持久化
│  ├─ market.rs                 # A 股交易时段与市场状态
│  ├─ quote.rs                  # 腾讯行情 GBK 文本解析
│  ├─ search.rs                 # smartbox 联想搜索与结果过滤
│  ├─ state.rs                  # storage 持久化与状态栏文本
│  ├─ text.rs                   # 界面语言判定与组件内部文案（中文 / English）
│  ├─ sync.rs                   # 批量拉取、节流、降级、任务与发布
│  └─ chart.rs                  # 日 K 与分时数据
├─ web/quotes.html               # 单文件 WebView 面板（无外部资源，自带中英目录）
├─ locales/zh-CN.json           # 清单文本的中文翻译，IDE 按界面语言套用
├─ icons/                       # 插件图标（明/暗）与侧边栏视图图标
└─ preview.png                  # 面板界面预览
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

在 **设置 › 插件** 中，链接插件出现在「为开发而链接」分组下，状态为「需要授权」。选中后点「查看权限…」并允许；开发循环里改代码后执行 `openidea-plugin build`，再在插件详情点「从磁盘重新加载」。若同一 ID 的市场版本已安装，**已安装版本优先于链接**，需要先卸载已安装副本，或完全退出 IDE 后重开。

## 发布

```sh
openidea-plugin build                                   # 必须先跑：只有它会写 dist/plugin.wasm
OPENIDEA_PLUGIN_KEY=/path/to/publisher.key ./script/release.sh
```

`script/release.sh` 做三件事：build、比对 `dist/plugin.wasm` 与 `target/wasm32-wasip2/release/*.wasm` 的哈希、校验包内组件与视图文件，任一不符即拒绝签名。

这条防护不是形式主义，它对应一次真实事故：

- `pack` 只读 `dist/plugin.wasm`，而 `cargo build --target wasm32-wasip2` 只写 `target/`。两者混用会把**上一次**的组件二进制打进包，命令行输出看不出任何异常。
- 0.2.2 与首个 0.2.3 都因此带着 0.2.0 的组件发布，表现为「界面语言切换不生效」。
- 自查方法：`grep -c sessionPolicy dist/plugin.wasm`，为 0 就说明拿的是旧二进制。

登记顺序固定为：签名打包 → 上传 GitHub Release → 更新 `publish/*.toml` → 提交登记 PR。**已合并的登记条目不可再替换 Release 资产**——哈希会失配，届时只能另提更正 PR。


## 已知边界

- 行情接口为公开非官方接口，可能限流或改字段；字段解析已做容错，但无法保证不间断。
- 「持仓」是本地手动记录的成本与数量，用于估算浮动盈亏；不连接券商账户，不提供条件单与下单，图表仅用于查看，不构成投资建议。
- 涨跌提醒只在面板运行期间生效，阈值状态随插件实例重置；同一只股票在同一方向上只提醒一次。
- 刷新间隔下限 3 秒由面板控制；高频刷新可能触发数据源限流，建议 10 秒及以上。
- 颜色默认遵循 A 股习惯（红涨绿跌），可切换为海外配色或色盲友好配色，同时保留 `+/-` 文本；港股价格至少保留 3 位小数。
- WebView 没有本地存储，界面改动需要更换页面文件名或重启 IDE 才会加载（宿主按 URL 缓存页面）。
