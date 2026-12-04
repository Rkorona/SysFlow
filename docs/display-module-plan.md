# 显示与刷新率模块开发文档

> 模块 id：`display`｜协议位置：`docs/protocol.md` §3.27（预留）｜状态：设计定稿，待开发
> 编写：2026-11-28｜对应 crate：`sysflow-modules/src/display/`
> 相关：`docs/protocol.md` §3.4/§3.5/§3.6/§3.7、`docs/event-system.md`、`docs/modules/cpu.md`（熄屏档位）

## 0. 一句话定位

管理「屏幕怎么亮、亮多久、跑多少 Hz」：亮度、自动亮度、息屏时间、刷新率上限/下限、色彩与夜间模式。
**不**负责屏幕开关检测，**不**负责熄屏 CPU 档位。

## 1. 目标与非目标

### 1.1 目标（v1）

| 能力 | 形态 | 说明 |
| --- | --- | --- |
| 当前亮度 / 最大亮度 | 只读 item | 直接读 backlight 节点，进 snapshot |
| 亮度调节 | verb | 滑杆松手时调用一次，不做持久化 |
| 自动亮度开关 | item（不持久化） | `settings system screen_brightness_mode` |
| 息屏时间 | item（不持久化） | `settings system screen_off_timeout` |
| 刷新率上限 / 下限 | item（不持久化） | `settings system peak_refresh_rate` / `min_refresh_rate` |
| 当前刷新率 / 可选档位 | item + `display info` | `dumpsys display` 解析，30 s 磁盘缓存 |
| 色彩模式 / 夜间模式 | item（能力探测后出现） | 部分 ROM 无对应接口时整项隐藏 |
| 亮度 / 刷新率历史 | history | 300 s 采样 |
| 显示设置变更事件 | event | 亮度模式、刷新率、色彩模式变更 |

### 1.2 非目标（明确不做）

1. **不新增屏幕开关轮询。** 屏幕状态检测已经由 `core/sysflow-core/src/screen.rs` 的 `ScreenWatcher` 在守护进程里独占；显示模块不允许再起第二个 `dumpsys power` 循环。需要屏幕状态时读 `ScreenWatcher` 已有的缓存，或走 `display state` verb（只读、直接转发一次 `dumpsys power`）。
2. **不动熄屏 CPU 档位。** `cpu.screen_off.*` 仍然属于 cpu 模块（`docs/modules/cpu.md`）。
3. **不改分辨率 / DPI。** 高风险、收益低，且与 `wm size`/`wm density` 的恢复语义纠缠，v1 不做。
4. **不做 DC 调光 / HDR 开关等厂商私有接口。** 只有在探测确认存在通用节点时才作为后续增量。
5. **不做逐应用刷新率。** Android 12+ 的 `cmd display set-user-preferred-display-mode` 留给 v2，先在文档里记为候选。

## 2. 架构定位

| 维度 | 决策 | 理由 |
| --- | --- | --- |
| module id | `display` | 事件总线已经使用 `display` 作为 module id（`screen_detection_fallback`、`screen_transition_failed`，见 `docs/events-catalog.md`）。沿用同一 id，避免「同一概念两个模块名」。当前没有任何模块注册 `display`，不会冲突。 |
| 参与 `snapshot` | 是 | 只放纯文件读取项（backlight sysfs），`collect(None)` 目标 < 2 ms |
| 参与 `history` | 是 | 300 s 采样 |
| 参与守护进程 drift | **否** | settings 型值由 Android 自己持久化；守护进程每 10 s 把用户在系统设置里的修改改回去是不可接受的 |
| 参与 boot replay | **否** | 同上：值已经在 settings 数据库里，重放只会覆盖用户的新选择 |
| `in_snapshot()` | Step 1/2：**false**；Step 3 起 true | 空的 section 不该搭上每 2 s 的 snapshot |
| `probe()` 成本 | < 5 ms | 只 `stat` backlight/settings 路径，不 fork |

**关键设计决策 D1：settings 型值一律 `persist: false`。**
`screen_timeout`、`auto_brightness`、`peak/min_refresh_rate`、`color_mode` 都是 Android 自己持久化的系统设置。SysFlow 不复制一份到 `config.json`，因此不参与 `apply-boot`、`check`、drift 修复与 safe-mode 恢复。代价是拿不到 registry 自动发出的 `settings_applied` 事件，所以模块在 `apply` 内部自己发语义更精确的 `display_*` 事件（§6.2）。

**关键设计决策 D2：亮度是 verb 不是 item。**
亮度是「此刻的旋钮」，不是「策略」。若做成持久化 item，守护进程每 10 s 的 drift 修复会与用户的每一次手动调整打架；而自动亮度本来就由框架接管。因此：
- 只读 item 提供当前值（snapshot 用）；
- `display brightness <1..100>` 负责写入；
- APK 在滑杆 **松手** 时调用，不在拖动过程中调用。

## 3. 数据来源矩阵（待测）

> 所有路径都经 `Sysfs::resolve` 读取，保证宿主机 fake root 可测。**待测** 单元格由 Step 1 的
> `sysflow display probe` 在真机填写，禁止凭猜测填入。

| 能力 | 首选来源 | 回退 | 失败时表现 | 观察值 |
| --- | --- | --- | --- | --- |
| backlight 节点 | `/sys/class/backlight/*/brightness` | 无 | `brightness` 相关项全部省略，模块仍可用 settings 部分 | 待测 |
| 最大亮度 | `/sys/class/backlight/<node>/max_brightness` | 无 | `display.brightness_max_raw` 省略 | 待测 |
| 当前刷新率 | `dumpsys display`（含 `mActiveModeId`/`Mode` 行，解析规则待定） | `dumpsys SurfaceFlinger` 的 `activeMode` | 刷新率相关项与 `refresh_rate` feature 一起消失 | 待测 |
| 可选刷新率档位 | 同上，从 mode 列表去重取 Hz | 无（**不猜** 60/90/120） | `display.peak_refresh_rate` 不出现 | 待测 |
| 息屏时间 | `settings get system screen_off_timeout` | `dumpsys power` 的 `mScreenOffTimeoutSetting` | `screen_timeout` feature 消失 | 待测 |
| 自动亮度 | `settings get system screen_brightness_mode` | 无 | `auto_brightness` feature 消失 | 待测 |
| 刷新率上下限 | `settings get system peak_refresh_rate` / `min_refresh_rate` | 无 | 该 feature 消失 | 待测 |
| 色彩模式 | `cmd color_display get-color-mode`（候选，待测） | `settings get secure display_color_mode`（候选） | 整项隐藏 | 待测 |
| 夜间模式 | `cmd uimode night`（候选，待测） | `settings get secure night_display_activated`（候选） | 整项隐藏 | 待测 |
| 屏幕状态 | `dumpsys power`（`display state` verb，3 s 超时） | `screen.rs` 的亮度启发式 | `state:unknown` | 待测 |

### 3.1 Step 1 探测命令（真机执行，输出存档）

```sh
sysflow display probe --pretty > /sdcard/display-probe.json
# 探针内部会额外记录以下原始输出（截断存储）：
dumpsys display | head -120
cmd display help            # 是否存在、有哪些子命令
cmd uimode help
settings get system screen_off_timeout
settings get system screen_brightness
settings get system screen_brightness_mode
settings get system peak_refresh_rate
settings get system min_refresh_rate
ls -l /sys/class/backlight/
cat /sys/class/backlight/*/{brightness,max_brightness}
```

**必须回答的问题**

- [ ] backlight 有几个节点，实际生效的是哪个（AOD 节点是否共存）
- [ ] `max_brightness` 数值（255 / 2047 / 4095 / 另一个）
- [ ] `settings get system screen_brightness` 的数值范围与 backlight 的关系（是否同一刻度）
- [ ] `dumpsys display` 中 mode 列表的**确切行格式**，以及当前 mode 的标识
- [ ] 该 ROM 是否存在 `cmd display`、`cmd color_display`、`cmd uimode`
- [ ] LTPO 机型上「当前刷新率」在静止画面下是否随时变化
- [ ] 息屏时间当前值的单位（ms）与可选档位
- [ ] `settings` 二进制的单次调用耗时（`time settings get system screen_off_timeout`）

## 4. 协议设计（§3.27）

### 4.1 schema items

| item | type | scope | risk | persist | unit | 说明 |
| --- | --- | --- | --- | --- | --- | --- |
| `display.brightness_pct` | readonly | global | low | false | % | **真机校准后改为** `round(screen_brightness / 255 * 100)`：sysfs 原始值经厂商 nits 曲线，不能当百分比（§3 观察列） |
| ~~`display.brightness_raw`~~ / ~~`brightness_max_raw`~~ | — | — | — | — | — | **已从 item 中移除**：非线性且设备相关，仅保留在 `display info` 作诊断 |
| `display.current_refresh_rate` | readonly | global | low | false | Hz | 当前显示模式的刷新率；读取失败时省略 |
| `display.screen_timeout_ms` | int_enum | global | low | false | ms | 选项：15000/30000/60000/120000/300000/600000/1800000，当前值不在集合内时追加 |
| `display.auto_brightness` | bool | global | low | false | — | `screen_brightness_mode == 1` |
| `display.peak_refresh_rate` | int_enum | global | low | false | Hz | 选项 = 本机可选档位（升序）；仅 `refresh_rate` feature 存在时出现 |
| `display.min_refresh_rate` | int_enum | global | low | false | Hz | 同上 |
| `display.color_mode` | enum | global | low | false | — | 选项由探测决定（如 `natural`/`boosted`/`saturated`）；无接口时整项不出现 |
| `display.night_mode` | enum | global | low | false | — | `off`/`auto`/`on`；无接口时整项不出现 |

**写入语义**

- 六个可写 item 的 `apply` 都遵守同一模板：**先校验 → 写 `settings` → 读回 → 比对 → 返回 read-back**。
- `settings` 写入统一走 `/system/bin/settings put <namespace> <key> <value>`，命令经 `command::run` 包装（默认 8 s 超时，实测应在 300 ms 内）。
- 读回必须**绕过缓存**（见 §5.2），否则「写成功但被 ROM 拒绝」会误报成功。
- 一个请求里同时改 `peak_refresh_rate` 与 `min_refresh_rate` 时，按 `min <= peak` 校验；顺序先 peak 后 min，第二步失败要回滚第一步（复用 storage 模块的 `written` 回滚模式）。
- 任何一项写失败：`invalid_arg`（参数/顺序问题）或 `io`（写失败），不改动其余项。

**明确拒绝**

- 请求里包含未出现的 item（例如设备没有 `refresh_rate` feature 却 set `display.peak_refresh_rate`）→ `invalid_arg`（由 schema 校验统一处理）。
- 请求带 `--persist`：这些 item 声明 `persist:false`，`Registry::set` 会直接返回 `invalid_arg`（已落地，见 `docs/protocol.md` §3.7 与 `registry::tests` 的四条用例）。理由是 D1 本身：写进 `config.json` 会在 `apply-boot` 重放，把 Android 在此期间改过的值覆盖回去。同一 item 不带 `--persist` 仍可正常设置，只是不被记住；混合请求整条拒绝，不做「存一半」。

### 4.2 verbs

#### `display probe`（开发者诊断，隐藏）

不改变任何状态，输出原始探测结果。结构：

```json
{"v":1,"ok":true,"data":{
  "backlight":["/sys/class/backlight/panel0-backlight"],
  "brightness_raw":812,"brightness_max_raw":2047,
  "settings_bin":"/system/bin/settings",
  "dumpsys_display_ms":41,
  "modes":[{"id":1,"width":1080,"height":2400,"hz":60},{"id":2,"width":1080,"height":2400,"hz":120}],
  "settings":{"screen_off_timeout":60000,"screen_brightness_mode":1,"screen_brightness":812,
               "peak_refresh_rate":null,"min_refresh_rate":null},
  "cmd_display":false,"cmd_color_display":false,"cmd_uimode":true,
  "notes":["dumpsys display: 3 mode lines"]
}}
```

#### `display info`

```json
{"v":1,"ok":true,"data":{
  "panel":{"width":1080,"height":2400,"density":420,"max_hz":120,"min_hz":10,
            "hdr":["HDR10"],"bit_depth":8},
  "modes":[{"id":1,"hz":60,"width":1080,"height":2400},{"id":2,"hz":120,"width":1080,"height":2400}],
  "current":{"mode_id":2,"hz":120,"width":1080,"height":2400},
  "source":"dumpsys display"}}
```

- `panel` 中探测不到的字段**省略**（不写 0/null）。
- `hdr` / `bit_depth` 仅在 `dumpsys display` 明确给出时输出。

#### `display brightness <pct> [--keep-auto]`

```json
{"v":1,"ok":true,"data":{
  "requested_pct":60,"applied_pct":60,"raw":1229,"max_raw":2047,
  "auto_brightness_before":true,"auto_brightness_after":false,
  "calibrated_scale":255,"mismatch":false,"ms":210}}
```

- 语义与系统滑杆一致：自动亮度开启时，改亮度会**自动关闭自动亮度**（除非 `--keep-auto`）。
- `pct` 限制 1..100；超出 → `invalid_arg`。
- `applied_pct` 来自**写后重新读取的 backlight 原始值**（不是回显请求）。
- 写入路径：`settings put system screen_brightness <raw_settings>`；`raw_settings = round(pct * scale / 100)`，`scale` 默认 255。
- 校准：若 `|applied_pct - pct| > 5`，按 `scale' = clamp(round(scale * pct / applied_pct), 16, 65535)` 修正并重试一次，成功后写回 `state/display.json`；仍偏差 → `mismatch:true`（不报错）。

#### `display state`

```json
{"v":1,"ok":true,"data":{"state":"on","source":"dumpsys power","age_ms":0}}
```

只读转发；`dumpsys` 失败返回 `state:"unknown"`，`source` 说明原因。**不**参与事件、不参与 history。

### 4.3 `caps` features

`display` 的 features 是自由字符串，客户端缺什么就隐藏对应控件：

| feature | 出现条件 |
| --- | --- |
| `backlight` | 至少一个 `/sys/class/backlight/*/brightness` 可读 |
| `brightness_set` | `backlight` + `settings` 可执行 |
| `auto_brightness` | `settings get system screen_brightness_mode` 可读 |
| `screen_timeout` | `settings get system screen_off_timeout` 可读 |
| `refresh_rate` | `dumpsys display` 解析出至少两个不同 Hz 的 mode |
| `refresh_rate_set` | `settings` 可执行且 `peak_refresh_rate` 键存在（读得到 `null` 也算存在） |
| `color_mode` | 色彩接口探测成功 |
| `night_mode` | 夜间模式接口探测成功 |
| `info` | `display info` 可用（至少能解析出分辨率） |

**未支持时**：`display` 模块整体 `unsupported` 只在「既没有 backlight 也没有 settings」时出现；否则模块 supported，缺的能力靠 feature 关闭。

### 4.4 错误与降级

| 情况 | 行为 |
| --- | --- |
| 没有 backlight 节点 | 亮度相关项省略，`backlight` feature 缺省 |
| `settings` 不存在 | 所有 settings 型项与 feature 消失，只剩只读部分 |
| `dumpsys display` 超时 | 刷新率项省略（30 s 内不重试，避免拖慢轮询） |
| mode 列表只有一种刷新率 | `refresh_rate` feature 不出现（没有可选项就没有意义） |
| 写入被 ROM 忽略 | `mismatch` 报告，不重试第二次；UI 提示「该设置被系统拒绝」 |
| LTPO 静止降频 | `current_refresh_rate` 反映**当前**值，UI 只展示不据此判断上限 |

## 5. 写入、缓存与安全

### 5.1 风险面

| 操作 | risk | 失败后果 | 回滚 |
| --- | --- | --- | --- |
| 亮度 | low | 亮度未变或过亮/过暗 | 重新设置一次即可；无持久化副作用 |
| 息屏时间 | low | 屏幕不熄或过早熄灭 | 系统设置手动改回 |
| 自动亮度 | low | 亮度不再自适应 | 手动改回 |
| 刷新率上下限 | low | 高刷不启用或掉帧 | 手动改回；部分 ROM 忽略该键（`mismatch`） |
| 色彩/夜间模式 | low | 显示观感变化 | 手动改回；这两项默认不出现，除非探测确认 |

所有可写项在 `set` 时受 registry 统一约束：**safe mode 下 `set` 直接 `safe_mode` 报错**（与其它模块一致）。
`display brightness` 属于手动立即生效动作，与 `process stop` 同级，不受 safe mode 拦截（协议 §3.7 的既有约定：自动写暂停，手动动作保留）。

### 5.2 磁盘缓存（`<data_dir>/state/display.json`）

CLI 每次调用都是**新进程**，进程内缓存没有意义，因此缓存必须落盘：

```json
{"v":1,"ts":1732800000,"dumpsys_display_ms":41,
 "modes":[{"id":1,"hz":60,"width":1080,"height":2400}],
 "current":{"mode_id":2,"hz":120},
 "settings":{"screen_off_timeout":60000,"auto_brightness":false,
              "peak_refresh_rate":null,"min_refresh_rate":null},
 "brightness_scale":255,"last_peak_hz":120}
```

| 数据 | TTL | 备注 |
| --- | --- | --- |
| `settings` 各项 | 30 s | `snapshot` 每 2 s 轮询，30 s 内最多一次 `settings get` 组合调用 |
| mode 列表 / 当前 mode | 30 s | `dumpsys display` 约 40 ms，避免每 2 s 一次 |
| `brightness_scale` | 永久 | 校准结果，写入时更新 |
| `last_peak_hz` | 永久 | 仅用于事件去重 |

- 写入路径（`apply` / verb）**必须**绕过缓存：先写，再 `settings get` 冷读。
- 缓存损坏/版本不符 → 丢弃重建，不报错。
- 缓存写失败（磁盘满）→ 记日志，不影响主流程。

### 5.3 `collect` 成本预算

| 场景 | 目标 | 说明 |
| --- | --- | --- |
| `collect(None)`（snapshot） | < 2 ms | 只读 backlight 三个小文件 + 读缓存文件 |
| `collect(Some(keys))` 含 settings 项 | < 400 ms 首次 / < 2 ms 缓存命中 | 组合成一次 `settings get`？不行——`settings` 一次只能取一个 key，故最多 5 次串行；实测后决定是否合并为 `dumpsys` 解析 |
| `apply` 单项 | < 800 ms | 写 + 读回 |

> 如果 5 次 `settings get` 串行超过 400 ms，改用一次性 `settings list system` 输出全量键值并在内存中筛选（单次 fork，实测决定）。Step 1 必须记录两种方式的耗时。

## 6. 历史与事件

### 6.1 history（`history/display.jsonl`，300 s）

| series | 单位 | 来源 |
| --- | --- | --- |
| `brightness_pct` | % | backlight 原始值 / max |
| `refresh_hz` | Hz | 缓存中的当前 mode（采样时刻冷读一次，5 min 一次可接受） |
| `auto_brightness` | 0/1 | settings 缓存 |

首样本缺失（例如刷新率第一次读取失败）时**省略该字段**，不写 0（与 battery/mem 的约定一致）。

### 6.2 events（module `display`）

| category | event_type | severity | 触发 | 去重 |
| --- | --- | --- | --- | --- |
| `power` | `display_refresh_rate_changed` | notice | `peak_refresh_rate` 生效值变化（含首次设置） | key `display.refresh`，30 s |
| `power` | `display_brightness_mode_changed` | info | 自动亮度开/关变化 | key `display.auto_brightness`，30 s |
| `display` | `display_color_mode_changed` | info | 色彩模式变化（仅 feature 存在时） | key `display.color_mode`，30 s |

- 事件由模块在 `apply` / `sample` 内发出（与 mem/storage 在 `sample()` 内发事件同一模式），**APK 不推断、不补发**。
- 必须同步更新 `feature/home/EventCopy.kt` 的中文标签，并运行 `python3 tools/check-events.py` 重新生成 `docs/events-catalog.md`。
- 不使用 `display_screen_state` 之类的高频事件：屏幕开关仍由守护进程既有的 `display` 事件表达。

## 7. APK 页面

新增 `feature/display/`：

| 文件 | 职责 |
| --- | --- |
| `DisplayScreen.kt` | 页面骨架：亮度吸顶卡、刷新率分段控件、屏幕设置列表、面板信息、历史曲线 |
| `DisplayViewModel.kt` | `display schema/get`、滑杆松手触发 `display brightness`、错误与 mismatch 提示 |
| `DisplayModels.kt` | 解析 proto/JSON 的本地模型（不放 Protocol.kt，协议模型仍由 Rust 生成） |

页面结构：

1. **亮度**：大号滑杆（0..100，最小 1）+ 自动亮度开关；拖动只更新本地 UI，松手 300 ms 防抖后发一次 verb。
2. **刷新率**：分段控件（来自 schema 的 `int_enum.options`）+ 当前值；没有 `refresh_rate` feature 时整块隐藏。
3. **屏幕**：息屏时间（下拉）、色彩模式、夜间模式（能力探测后逐项出现）。
4. **面板信息**：分辨率、密度、最大/最小 Hz、HDR（只读，来自 `display info`）。
5. **历史**：最近 24 h 亮度曲线（复用 `core/ui/components/Chart.kt`）。

导航与入口：

- `ModuleHubScreen.kt` 增加「显示管理」卡片（图标 `Icons.Rounded.BrightnessMedium`，tone 复用 `sysFlowColors.tones` 中的中性色，不新增主题色）。
- `ui/SysFlowApp.kt` 注册路由；返回时保留 Modules tab 选中（沿用现有 `Destination` 约定）。
- 页面文案沿用仓库现状：直接内联中文（`strings.xml` 目前只有 4 条导航文案）。

轮询策略：页面可见时 5 s 拉一次 `get`（settings 走 30 s 缓存）；滑杆拖动期间暂停轮询，避免回写抖动。

## 8. 实施步骤

> 每一步都要能独立合并、独立验证；不允许「全部写完再测」。

**Step 0 协议冻结（0.5 d）**
- 确认 §4 的 item/verb/feature/event 名称，写进本节表格；在 `docs/protocol.md` §3.27 放一个「Status: designed, not implemented」占位小节。
- ~~增加 registry 守卫~~ 已完成（2026-11-28）：`Registry::set` 对含 `persist:false` 的 `--persist` 请求返回 `invalid_arg`，`registry::tests` 覆盖拒绝、混合请求、临时设置、正常持久化四条路径，协议 §3.7 已同步。本步只剩协议占位。
- 不改 `PROTOCOL_VERSION`（新增模块属增量；若实现中必须改信封，再按 §5 清单执行）。
- 验收：`sh tools/check-protocol.sh` 通过。

**Step 1 设备探测（0.5 d）** — 已完成（2026-11-28）
- `sysflow display probe` 已实现（`core/sysflow-modules/src/display/probe.rs` +
  `core/sysflow-cli/src/display_probe.rs`）：回显 backlight 节点、逐键 `settings get` 耗时、
  `dumpsys display` 的 mode 行与摘要、`cmd`/`wm` 可用性，失败只记 `notes` 不中断。
- 真机已跑两次（自定义窗口 / 恢复系统默认），输出存档在 `/sdcard/display-probe.json`，§3 矩阵已回填。
- 验收：§3 所有待测格子有值或明确写「无」。

**Step 2 骨架 + 能力探测（0.5 d）** — 已完成（2026-11-28）
- `core/sysflow-modules/src/display/{mod.rs,probe.rs,tests.rs}`，已注册到 `sysflow-modules/src/lib.rs`；
  `sysflow-cli/src/main.rs` 已加 `display probe` 分发。
- `probe()` 只做 stat 与一次目录列举；`features` 本步只发 `backlight`（理由见 §11 的偏差记录）。
- 验收：11 条单测覆盖「无节点无 settings → unsupported」「只有 backlight」「只有 settings」
  「schema 空但 supported」「collect 空」「不在 snapshot」「apply 拒绝」与探针各块。

**Step 3 只读 items（0.5 d）** — 已完成（2026-11-28，真机校准后定稿）
- `backlight.rs` 落地（节点选择与百分比规则，`pct` 对 `max=0` 的节点返回「未知」而不是 0）。
- `settings.rs`（一次 `settings list system` + 逐键回退 + 60 s 缓存）、`refresh.rs`（`dumpsys display` 解析 +
  30 s 缓存）、`info.rs`（`display info` verb）。
- 两个只读 item：`display.brightness_pct`（改由 settings 推导）与 `display.current_refresh_rate`；
  `in_snapshot()` 打开。
- 验收：19 条 display 单测（含真机 dump fixture）+ 冷/热缓存实测（冷 2 次 fork、热 0 次）。

**Step 4 settings 读 + 磁盘缓存（1 d）** — 已并入 Step 3（2026-11-28）
- `settings.rs` 的读取与缓存随只读项一起落地：一次 `list system`、逐键 `get` 回退、60 s 缓存
  （真机实测 23–27 ms/键，比计划假设的 200–400 ms 快一个数量级，见「真机校准」）。
- 缓存文件按模块拆成 `display-settings.json` / `display-refresh.json`，而不是计划里的单个
  `state/display.json`：两者的 TTL 不同（60 s / 30 s），拆开才能各自失效。

**Step 5 写入路径（1 d）** — 已完成（2026-11-28），事件待 Step 7
- `apply.rs`：screen_timeout / auto_brightness / peak / min 四项；先校验（`min <= peak`，对「只改一侧」
  的请求用当前值补另一边）→ 写 `settings put system`（先 peak 后 min）→ **绕开缓存冷读回** → 回
  `applied`/`mismatch`；第二步写失败时回滚第一步。
- 写成功后删除 settings 缓存，避免下一次 `get` 读到写前的值。
- 刷新率用 `int_range`（24..240）而不是计划里的 `int_enum`：`int_enum` 的选项来自 mode 列表，
  而 `schema()` 每次 `set` 都会跑，让它 fork `dumpsys` 不划算，冷缓存时还会给出空选项。真实
  mode 列表由 `display info` 提供，框架对不在表内的值自行取整，读回会如实反映。
- 验收：7 条写入单测（写成功、数值比较、上下限校验、回滚、缓存失效、`get` 返回全部 item 当前值）。

**Step 6 亮度 verb + 校准（1 d）** — 已完成（2026-11-29），校准部分作废
- `display brightness <pct> [--keep-auto]`：写 `settings put system screen_brightness <round(pct*255/100)>`，
  冷读回算百分比；自动亮度开启时先切手动（与系统滑杆一致），写入失败则恢复自动模式。
- **校准方案作废**：真机证明 sysfs 与用户刻度非线性（119/12750 = 0.9 % vs 框架 4.6 %），
  第二次运行进一步验证 `72/255 = 28.2 %` 与框架 `27.97 %` 只差 0.25pp。因此不需要、也不应该按节点校准，
  全部走 `settings` 刻度。
- 验收：7 条单测（刻度换算、两端、自动模式、`--keep-auto`、范围拒绝、写失败回滚、缓存失效）+
  CLI 往返实测。

**Step 7 历史与事件接线（0.5 d）** — 已完成（2026-11-29）
- `sample()` / `sample_interval()`，事件去重；更新 `docs/events-catalog.md`。
- 验收：`sysflow history display --since 1h` 有曲线；事件在 APK 事件页出现且中标签正确。

**Step 8 APK 页面（2 d）** — 已完成（2026-11-29）
- `feature/display/*`、hub 卡片、路由、事件标签。
- 验收：`./gradlew :app:testDebugUnitTest :app:assembleDebug`；真机交互全流程；后台不受影响。

**Step 9 收尾（0.5 d）** — 已完成（2026-12-03）
- 新增 `docs/modules/display.md`（记录实测值、路径矩阵、降级原因、验收记录）；README 更新；
  `sysflow display probe` 的输出摘要贴进文档。
- 验收：协议 §3.27 / README / `mod.rs` 头注释的状态位与实现一致；§10 十项真机验收全部通过。

合计约 **7.5 人日**。

### 实现记录

| 日期 | 步骤 | 内容 | 验证 |
|---|---|---|---|
| 2026-11-28 | Step 0 | 协议 §3.27 占位；`--persist` 对 `persist:false` item 的 registry 守卫 | `cargo test`、`tools/check-protocol.sh` |
| 2026-11-28 | Step 1 | `display probe`：backlight 节点、settings 逐键耗时、dumpsys mode 行、cmd/wm 探测 | 11 条 display 单测 + 宿主机 e2e |
| 2026-11-28 | Step 2 | 模块注册；`caps` 的 `backlight` 判定；`schema` 空、`in_snapshot()` false | 同上；`display caps/schema/get/probe` 手测 |
| 2026-11-28 | Step 3 | 两个只读 item、`settings.rs`/`refresh.rs` 与其缓存、`display info`；`in_snapshot()` true | 19 条单测 + 真机 dump fixture + 冷/热缓存实测 |
| 2026-11-28 | Step 5 | 四个可写 item 与 `apply.rs`（校验、写入、冷读回、回滚、缓存失效） | 27 条 display 单测 + CLI 往返（含 `--persist` 拒绝） |
| 2026-11-29 | Step 6 | `display brightness` verb：255 刻度写读、自动亮度接管、`--keep-auto`、失败回滚 | 39 条 display 单测 + CLI 往返实测 |
| 2026-11-29 | Step 7（事件） | 模块自持 `EventStore`，`apply`/亮度 verb 在**读回之后**发 `display_refresh_rate_changed` / `display_brightness_mode_changed`；被 ROM 忽略的写入不发事件 | 43 条单测 + CLI 落库验证 + 事件目录重生成 + `--strict-labels` |
| 2026-11-29 | Step 7（历史） | 300 s 采样 `brightness_pct` / `refresh_hz` / `auto_brightness`，缓存背书、缺值省略 | 45 条单测 |
| 2026-11-29 | Step 8（APK） | 显示管理页：亮度滑杆（松手写）、刷新率窗口（缺席显示「系统默认」）、息屏芯片、面板信息、24h 曲线；hub 卡片 + 路由 + Koin + 主题色调 | `:app:testDebugUnitTest` + `:app:assembleDebug` |
| 2026-12-03 | Step 9（收尾） | `docs/modules/display.md`、README、协议 §3.27 状态与 `mod.rs` 头注释回填；§9.3 清单勾选 | `cargo test -p sysflow-modules display`（45 passed） |
| 2026-12-03 | 真机验收 | §10 十项全部通过 | 记录见 `docs/modules/display.md` 的 Device acceptance |

与计划的偏差（均为有意为之）：

1. **探针接受注入的命令执行器**（`probe::run_with`），`run()` 只是把真实 `command::run` 绑进去。
   原因：单测里 fork `/bin/sh` 在负载下会偶发失败（实测 40 次里 1 次），把解析与进程执行解耦后
   完全确定性；也顺带让「某条命令失败只记在该键上」可以被直接单测。这与
   `ScreenWatcher::with_power_source` 是同一模式。
2. **`caps` 本步只发 `backlight`**：其余 feature 与能兑现它的 item 一起出现，避免客户端画出
   没有实现支撑的控件。
3. **`in_snapshot()` 在 Step 2/5 期间曾为 false**：Step 3 的只读项落地时打开为 true，避免在项还没实现时每次 snapshot 多一个空对象。

真机探测与矩阵回填已完成（2026-11-28 / 2026-11-29 两次运行），Step 4 的两个可写项确认可用；
§10 的验收十项已于 2026-12-03 在参考机型上全部通过。

## 真机校准（2026-11-28）

第一次真机探测（Samsung / Android 16 / 1440x3120，`/sdcard/display-probe.json`）推翻了三个假设，
完整测量记录在 `docs/modules/display.md`：

| 原假设 | 真机 | 采用的改动 |
|---|---|---|
| 亮度百分比可由 `raw/max` 得出（并据此校准写入刻度） | 节点 119/12750 = 0.93 %，框架报 4.6 %，settings 13/255 = 5.1 %；厂商 nits 曲线介入 | `brightness_pct` 改由 `screen_brightness/255` 推导；原始节点降级为 `display info` 诊断值；§4.2 的写入刻度校准方案作废 |
| `settings` 每次 200–400 ms，5 键需批量或长缓存 | 单键 23–27 ms，`list system` 23 ms/440 行 | 一次批量 `list system`，仅在缺键时逐键回退；缓存 60 s 仅用于压掉每 2 s 的轮询 |
| 色彩/夜间模式可用 `cmd` 接口（能力探测后出现） | `cmd display`/`cmd uimode`/`cmd color_display` 全部 exit 255 | 两项从 v1 移除，不再保留永不出现的 feature |
| 探针的 mode 行足够写出解析器 | 12 行上限在 `mActiveModeId` 自己的 `DisplayMode` 记录之前就截断了 | 上限提到 40 行；两次运行（自定义 / 恢复默认）已确认 AOSP 键生效，见下表 |

第二次真机运行（恢复系统默认动态刷新率）关闭了上一轮的疑问：

| 观察 | 自定义（第一次） | 系统默认（第二次） |
|---|---|---|
| `peak_refresh_rate` / `min_refresh_rate` | `120.0` / `80.0` | 两个键都不存在（`settings get` 返回字面量 `"null"`） |
| `mDisplayModeSpecs.primary` | `(80.0 120.0)` | `(60.0 120.0)` |
| `mActiveModeId` → 实际 | 1 → 80 Hz | 3 → 60 Hz |
| `screen_brightness` / 框架亮度 | 13 / 0.0464 | 72 / 0.2797 |

结论：这两个 AOSP 键在本 ROM 上**生效**（自定义时下界 60→80 随之变化，清空后回到 60）；
用户所说的「固定 80」实际抬高的是**下限**，上限仍是 120。因此 Step 4 的两个可写项可用，
但「未设置」是默认状态，客户端必须显示为「系统默认」而不是编造 60/120。

顺带验证了亮度公式：`72/255 = 28.2%` 与框架 `27.97%` 只差 0.25pp，而 sysfs 是 `714/12750 = 5.6%`。

另外两处小改动：探针的 mode 行过滤改为只认 `DisplayMode{`/`mActiveModeId=`/`supportedRefreshRates`/
`renderFrameRate`（首次跑时 "Mode" 子串把 `mSafeMode` 等打了进来，挤掉了真正的 `DisplayMode` 行）；
`Backlight::pct()` 对 `max_brightness=0` 的节点返回 `None`。

## 9. 测试与质量门槛

### 9.1 host fake root

```text
sys/class/backlight/panel0-backlight/brightness        812
sys/class/backlight/panel0-backlight/max_brightness    2047
system/bin/settings                                    # stub 脚本，读写 state/settings.txt
system/bin/dumpsys                                     # stub，输出 fixtures/dumpsys_display.txt
```

- `settings` stub 用 `#!/system/bin/sh` 不行（fake root 下路径不存在），用 `#!/bin/sh`，内部读写 `$SYSFLOW_TEST_STATE`。
- `dumpsys` stub 同样用 `#!/bin/sh`，按参数输出不同 fixture。
- 超时/失败用例：stub 里 `sleep 10` 与 `exit 1` 各一个。

### 9.2 关键重构：backlight 选择逻辑

`screen.rs` 的「挑一个 backlight 节点」逻辑必须与显示模块一致，否则同一台机器上「屏幕状态」与「亮度条」会读到不同节点。

已落地（2026-11-28）：`core/sysflow-core/src/backlight.rs`

```rust
pub struct Backlight { pub name: String, pub raw: u64, pub max: Option<u64> }
pub fn list(fs: &Sysfs) -> Vec<Backlight>;   // 读不出的节点静默丢弃，不让整次扫描失败
pub fn best(fs: &Sysfs) -> Option<Backlight>; // 当前亮度最高；平手取名字序第一个（与 watcher 的严格 > 一致）
pub fn pct(raw: u64, max: u64) -> u8;         // 0 保持 0，其余钳到 1..=100
```

未做（可后续清理）：`screen.rs` 仍保留自己的私有 helper —— 它带「缓存节点路径、节点消失后重扫」的行为，
属于守护进程的关键路径。显示模块的 probe / info / caps 已统一走 `backlight::list` / `backlight::best`；
两处策略一致、各自有单测，但要合成一份实现还得把节点缓存搬进 `backlight`。
在那之前两处逻辑一致（同一策略、同一单测边界），但只有一份共享实现用于读取。

### 9.3 单测清单

- [x] backlight：无节点 / 单节点 / 多节点 / max 缺失 / raw > max（钳制） —— `backlight.rs` 5 条
- [x] `pct` 边界：0 → 1，max → 100 —— `pct_edges_are_clamped`
- [x] settings 缓存的 TTL —— `collect_serves_from_cache_without_running_a_command`、`stale_cache_is_ignored`
      （损坏的 JSON 走解析失败 → 视为无缓存，未单独设用例）
- [x] `apply` 的 read-back / mismatch / 回滚顺序 —— `apply_*` 6 条
- [x] 亮度写入的 255 刻度与两端钳制（原「校准公式」已作废，见「真机校准」） ——
      `brightness_covers_both_ends_without_writing_zero`
- [x] `dumpsys display` 解析器容错：参考机型 fixture + 空 dump + 伪 mode 行（AOSP / MIUI 样本仍未采集）
- [x] `display info` 缺字段省略（不是 null/0） —— `collect_omits_values_it_could_not_read`

### 9.4 质量门槛

```sh
cd core && cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test
./gradlew :app:testDebugUnitTest :app:assembleDebug
python3 tools/check-events.py --check
sh tools/check-protocol.sh && sh tools/check-version.sh
```

## 10. 设备验收清单

**2026-12-03：以下十项在参考机型（Samsung / Android 16 / 1440x3120）上全部通过**，逐项记录见
`docs/modules/display.md` 的「Device acceptance」。

1. **亮度**：20/50/80 三档与系统设置滑杆一致；开着自动亮度时调亮度会关闭自动亮度；`--keep-auto` 保持。
2. **刷新率**：设置 60/90/120（本机档位）后，开发者选项「显示刷新率」叠加层与 `display info` 一致。
3. **息屏时间**：设为 30 s / 5 min，两档实测生效。
4. **自动亮度**：关闭后强光下亮度不再自动变化；重新打开恢复。
5. **重启**：所有值由 Android 自己保留（SysFlow 不重放）；`display` 不进 `config.json`。
6. **守护进程不打架**：在系统设置里改息屏时间，10 分钟内不被 SysFlow 改回（drift 未启用）。
7. **缓存**：`time sysflow display get` 冷/热两次耗时；`snapshot` 里 display 段耗时可忽略。
8. **事件**：改刷新率后事件页出现一条 `display_refresh_rate_changed`，中文标签正确。
9. **APK**：滑杆不卡顿（拖动期间不发请求）、后台不轮询、无 `refresh_rate` 的机型上整块隐藏。
10. **降级**：拿掉 fake settings（模拟 ROM 无 settings）时模块仍有只读亮度，不报错。

## 11. 风险与待决问题

| # | 风险 / 问题 | 影响 | 处置 |
| --- | --- | --- | --- |
| R1 | `settings get` 单次 200–400 ms，5 个键串行可能超预算 | 页面卡顿 | Step 1 实测；超 400 ms 改 `settings list system` 一次取全量 |
| R2 | `dumpsys display` 格式厂商差异大 | 刷新率解析失败 | 解析器容错 + 样本驱动；失败即关 feature，不猜 |
| R3 | LTPO「当前刷新率」随时变化 | 展示抖动 | 只展示、不据此推断上限；UI 文案写「当前」 |
| R4 | 亮度刻度未知（255 vs 4095 vs 面板原始值） | 滑杆不准 | 校准机制（§4.2）；首测记录 |
| R5 | 部分 ROM 的 `peak_refresh_rate` 被忽略 | 用户以为设置无效 | `mismatch` + UI 明确提示「系统未接受」 |
| R6 | AOD 机型 backlight 恒非 0 | 亮度条与观感不一致 | 读取时优先非 AOD 节点（Step 1 决定规则） |
| Q1 | 是否需要在 v1 暴露色彩模式？ | 范围 | 默认「探测到才出现」；若两家 ROM 都无稳定接口，直接砍掉 |
| Q2 | 是否需要逐应用刷新率（v2）？ | 范围 | 留到 `cmd display` 探测结果出来再定 |

