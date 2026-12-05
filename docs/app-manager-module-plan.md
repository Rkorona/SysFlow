# 应用管理模块开发文档

> 模块 id：`app`｜协议位置：`docs/protocol.md` §3.28（预留）｜状态：设计定稿，待开发
> 编写：2026-11-28｜对应 crate：`sysflow-modules/src/app/`
> 相关：`docs/protocol.md` §3.25（process，同属 verb-only 形态）、`docs/modules/process.md`、`docs/event-system.md`

## 0. 一句话定位

以**包（package）**为单位管理应用：查看、冻结/启用、隐藏、导出 APK、清除数据、卸载与恢复。
进程级的 `process` 模块负责「正在跑的进程」，本模块负责「装在系统里的包」，两者互补、不重叠。

## 1. 目标与非目标

### 1.1 目标（v1）

| 能力 | 形态 | 说明 |
| --- | --- | --- |
| 应用清单 | verb | 名称/包名/UID/版本/APK 大小/是否系统/是否已停用，可搜索排序 |
| 应用详情 | verb | 版本、targetSdk、安装来源、首装/更新时间、APK 与数据目录、权限、是否可停用 |
| 冻结 / 启用 | verb | `pm disable-user` / `pm enable`，系统自己持久化 |
| 从桌面隐藏 / 恢复 | verb | `pm hide` / `pm unhide`（能力探测后才出现） |
| 导出 APK（含 split） | verb | `pm path` + 复制到用户目录 |
| 清除数据 | verb | `pm clear`，高风险，二次确认 |
| 卸载（当前用户）/ 恢复 | verb | `pm uninstall --user N` / `pm install-existing` |
| 保护名单 | verb + 状态文件 | 用户指定「永不操作」的包 |
| 导出/导入冻结清单 | verb | 换机、刷机后快速恢复 |
| 操作审计事件 | event | 每次改动都进事件日志 |

### 1.2 非目标（v1）

1. **不做应用市场 / 安装 APK 包内下载。** 只处理「已安装」的包。
2. **不做权限授予/撤销的批量界面。** v1 只读展示权限；写权限留给后续（AppOps 属 wakelock/mem 已有领域，避免三处重复实现）。
3. **不做批量全选冻结。** `process stop-all` 有明确的保护门；应用侧一次冻结几十个包风险太高，v1 只支持通过「导入清单」批量应用。
4. **不做多用户/工作资料 UI。** 协议保留 `--user N`，APK 只展示 user 0（见 §11 Q2）。
5. **不读应用私有数据。** 只统计大小，不打开内容。

## 2. 架构定位

| 维度 | 决策 | 理由 |
| --- | --- | --- |
| module id | `app` | 与 `process` 并列；不与已有的 `display`/`network` 冲突 |
| schema items | **无** | 所有操作是「对某个包做一件事」，不是「把一个值设成 X」。与 process 模块同一形态 |
| 参与 `snapshot` | **否**（`in_snapshot() == false`） | 清单需要 fork `cmd package`，绝不能进 2 s 轮询 |
| 参与 `history` | 否 | 没有时间序列价值 |
| 参与 drift / boot replay | **否** | 停用状态由 PackageManager 自己持久化，不需要 SysFlow 重放 |
| `probe()` | 只 `stat` `pm`/`cmd`/`packages.list` | 与 process 模块一致，`caps` 每次调用都要跑 |

**关键设计决策 A1：本模块不写 `config.json`。**
`pm disable-user`、`pm hide`、`pm uninstall --user 0` 的状态都保存在系统的 `packages.xml` 里，重启后依然有效。SysFlow 若再存一份并做 drift 修复，就会出现「用户手动启用了某应用，10 秒后被守护进程再冻结」的恶性循环。因此本模块：
- 不声明 schema item，不参与 `apply-boot`/`check`/`drift`；
- 只维护一份**模块私有状态** `<data_dir>/state/app.json`（保护名单、清单缓存、导出默认目录），它不是系统设置，也不参与恢复流程。

**关键设计决策 A2：破坏性操作必须显式确认。**
`pm clear` 会删除应用数据且不可恢复，`pm uninstall` 会移除应用。二者在 CLI 上要求 `--yes`，在 APK 上要求输入包名或长按确认；缺失确认时返回 `invalid_arg`，不执行。

**关键设计决策 A3：保护门优先于用户意图。**
与 `process` 模块的 protection gate 同构：平台 UID（<10000）、系统关键包、当前默认桌面、当前默认输入法、Settings、SysFlow 自身，默认拒绝操作；只有显式 `--force` 才放行，且回包里带 `"forced":true`，并记一条 warning 事件。

## 3. 数据来源矩阵（待测）

| 能力 | 首选来源 | 回退 | 失败表现 | 观察值 |
| --- | --- | --- | --- | --- |
| 包清单 | `cmd package list packages -f -U --user N` | `pm list packages -f -U` | 模块 `unsupported` | **22 ms / 694 包** (`package:<apk>=<pkg> uid:<uid>`) |
| UID → 包名 | `/data/system/packages.list` | `cmd package list packages -U` | 只显示包名，无 UID 归并 | **696 行 / 10 列**（含第 4 列 `dataDir`、第 8 列 `versionCode`、第 10 列 `installer`） |
| 已停用包 | `cmd package list packages -d` | 逐个 `dumpsys package`（慢，仅详情页） | 停用标记缺失 | **18 ms**（含用户冻结与系统停用包，`package:<pkg>`） |
| 包详情 | `dumpsys package <pkg>` | `cmd package dump <pkg>` | 详情页降级为清单字段 | **204 ms**（含 `versionCode`/`minSdk`/`targetSdk`/`versionName`/`pkgFlags`/`User 0:`） |
| APK 路径 / split | `pm path <pkg>` | `cmd package path <pkg>` | 导出功能关闭 | **24 ms**（`package:<path>`） |
| APK 大小 | `stat` 上一步的路径 | 无 | 省略 `apk_kb` | 本地 `stat` |
| 数据大小 | `du -s <dataDir>`（限时） | `dumpsys diskstats`（候选） | 省略 `data_kb` | **18 ms**（`1410\t/data/user_de/0/...`） |
| 默认桌面 | `cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.HOME` | `pm resolve-activity` | 该保护项失效（仅剩固定 denylist） | 不带 `-a MAIN` 返回 `No activity found`，已补 `-a android.intent.action.MAIN` |
| 默认输入法 | `settings get secure default_input_method` | 无 | 该保护项失效 | `com.google.android.inputmethod.latin/...` |
| 可停用性 | `dumpsys package` 的 `enabled=`/`stopped=` 与 `flags` | 无 | 不显示「可停用」提示 | `User 0: ... installed=true hidden=false suspended=false ... stopped=false ... enabled=0` |

> 公式：`dataDir` 来自 `packages.list` 第 4 列（形如 `/data/user/0/com.example`）。**不要**自己拼路径。

### 3.1 Step 1 探测命令

```sh
sysflow app probe --pretty > /sdcard/app-probe.json
# 探针内部记录：
which pm cmd dumpsys du stat
pm list packages -f -U --user 0 | head -5
cmd package list packages -d | head -20
dumpsys package com.android.settings | head -60
pm path com.android.settings
time du -s /data/user/0/com.android.settings
cmd package resolve-activity --brief -c android.intent.category.HOME
settings get secure default_input_method
head -3 /data/system/packages.list
```

**必须回答的问题**

- [x] `pm` 是否存在（新版 Android 可能只有 `cmd package`）—— `/system/bin/pm` 与 `/system/bin/cmd` 均存在
- [x] `cmd package list packages -f -U` 的确切输出格式（`package:/path/to.apk=com.x uid:10123`？）—— 确认完全一致（22 ms / 694 包）
- [x] `packages.list` 的列数与第 4 列格式（已有 10 列结论，复验一次）—— 确认 10 列，第 4 列含 `/data/user/0/...` 与 `/data/user_de/0/...`
- [x] `dumpsys package` 里 `versionName`/`versionCode`/`targetSdk`/`installerPackageName`/`firstInstallTime` 的行格式 —— 204 ms，全部确认
- [x] `pm list packages -d` 是否包含「被 SysFlow 停用」与「系统自带停用」两类 —— 18 ms，两类均包含
- [x] `pm hide` 是否仍可用（部分 ROM 已废弃）—— `supports.hide = true`（`suspend`/`uninstall_user`/`install_existing` 均为 `true`）
- [x] `du -s` 单个应用的耗时（决定是否只在详情页提供）—— 18 ms
- [ ] 系统应用的 `pm uninstall --user 0` 是否可用、`install-existing` 能否恢复

## 4. 协议设计（§3.28）

### 4.1 schema

`app` 模块**没有 schema item**：`schema()` 返回空 items（`supported:true`），与 `process` 一致。所有能力通过 verbs 暴露。

### 4.2 verbs

#### `app probe`（开发者诊断，隐藏）

```json
{"v":1,"ok":true,"data":{
  "pm":"/system/bin/pm","cmd":"/system/bin/cmd",
  "packages_list":"/data/system/packages.list","packages_list_lines":698,
  "list_ms":180,"detail_ms":90,"du_ms":40,
  "supports":{"hide":true,"suspend":false,"uninstall_user":true,"install_existing":true},
  "denylist":["android","com.android.systemui","com.android.phone"]
}}
```

#### `app list [--query Q] [--sort name|size|updated] [--filter all|user|system|disabled] [--user N] [--limit N] [--refresh]`

```json
{"v":1,"ok":true,"data":{
  "available":true,"elapsed_ms":180,"cached":false,"count":2,"truncated":false,
  "packages":[
    {"package":"com.example.app","uid":10123,"user":0,"version":"1.2.3","version_code":1203,
     "apk_kb":20480,"system":false,"disabled":false,"stopped":false,
     "first_install_ms":1690000000000,"last_update_ms":1700000000000},
    {"package":"com.android.settings","uid":1000,"user":0,"version":"14.0","version_code":14,
     "apk_kb":61440,"system":true,"disabled":false,"stopped":false,
     "first_install_ms":1600000000000,"last_update_ms":1600000000000}
  ]}}
```

- `limit` 钳制 1..500，默认 200；截断时 `truncated:true`。
- `label` **不在协议里**：APK 用 `PackageManager` 解析本地化名称与图标（已有 `QUERY_ALL_PACKAGES`）。
- 排序：`name`（包名字典序）、`size`（`apk_kb` 降序）、`updated`（`last_update_ms` 降序）。
- 结果缓存 60 s（`state/app.json`），`--refresh` 强制重取；安装/卸载事件会让缓存失效（见 §6）。

#### `app get <package> [--user N]`

```json
{"v":1,"ok":true,"data":{
  "package":"com.example.app","uid":10123,"user":0,
  "version":"1.2.3","version_code":1203,"target_sdk":34,"min_sdk":24,
  "installer":"com.android.vending","first_install_ms":1690000000000,"last_update_ms":1700000000000,
  "apk_path":"/data/app/~~abc/com.example.app-xyz/base.apk",
  "splits":["split_config.arm64_v8a.apk"],
  "apk_kb":20480,"data_kb":153600,"cache_kb":8192,
  "system":false,"disabled":false,"suspended":false,"stopped":false,"debuggable":false,
  "protection":{"protected":false,"reason":null,"needs_force":false},
  "permissions":{"granted":["android.permission.CAMERA"],"denied":["android.permission.READ_SMS"]}}}
```

- 未安装/已卸载 → `invalid_arg: package not installed`。
- `data_kb` / `cache_kb` 单独一段耗时（`du`），探测失败就省略；APK 大小优先。
- `protection.needs_force` 告诉 UI「这个包需要二次确认才允许操作」。

#### `app disable <package> [--user N] [--force]` / `app enable <package> [--user N]`

```json
{"v":1,"ok":true,"data":{
  "package":"com.example.app","user":0,"op":"disable",
  "before":false,"after":true,"verified":true,"forced":false,"ms":320}}
```

- 实现：`pm disable-user --user N <pkg>`，随后**重新读取停用集合**确认（`verified`）。
- 已在目标状态 → 不执行，`after` 与 `before` 相同，`ms:0`。
- `enable` 走 `pm enable --user N <pkg>`。
- 命中保护门且没有 `--force` → `invalid_arg` + `detail.reason`（`platform uid` / `system critical package` / `current launcher` / `current ime` / `sysflow itself` / `user protected`）。

#### `app hide <package>` / `app unhide <package>`

仅当 `probe` 的 `supports.hide` 为真时注册；否则 `unsupported`。语义：从桌面/启动器列表移除，但保留数据。
回包字段同 `disable`，`op` 为 `hide`/`unhide`。

#### `app clear-data <package> [--user N] --yes [--force]`

```json
{"v":1,"ok":true,"data":{
  "package":"com.example.app","user":0,"op":"clear_data",
  "before":{"data_kb":153600},"after":{"data_kb":0},"verified":true,"ms":900}}
```

- 无 `--yes` → `invalid_arg: clear_data requires --yes`。
- 执行 `pm clear --user N <pkg>`；`after.data_kb` 重新 `du`（允许省略）。
- **不**清除用户主动保护的数据目录（保护门同样适用）。

#### `app uninstall <package> [--user N] --yes [--keep-data] [--force]`

- 默认 `pm uninstall --user N <pkg>`（对该用户卸载，APK 仍在系统分区/app 目录，可恢复）。
- `--keep-data` → `pm uninstall -k --user N <pkg>`。
- 回包 `{"op":"uninstall","verified":!pm list packages ... contains pkg,"data_kept":bool}`。
- 卸载系统包：仅 `--user N` 卸载；不提供「彻底删除系统应用」（需要重挂载 `/system`，超出 v1）。

#### `app install-existing <package> [--user N]`

`pm install-existing --user N <pkg>`。用于恢复 `uninstall --user 0` 卸掉的应用；失败（包不存在）→ `invalid_arg`。

#### `app export-apk <package> [--dest <dir>]`

```json
{"v":1,"ok":true,"data":{
  "package":"com.example.app","dest":"/sdcard/Download/SysFlow/apps",
  "files":[{"name":"base.apk","bytes":20971520},{"name":"split_config.arm64_v8a.apk","bytes":3145728}],
  "ms":640}}
```

- 源路径来自 `pm path`；目标默认 `/sdcard/Download/SysFlow/apps/<package>/`。
- 目标目录不存在则创建；写失败 → `io`。
- 只复制，不解包、不签名、不安装。

#### `app export-list [--dest <file>]`

```json
{"v":1,"ok":true,"data":{
  "dest":"/sdcard/Download/SysFlow/apps/frozen-20261128.json","count":12,
  "packages":["com.a","com.b"]}}
```

文件格式（**带版本号**，供换机/刷机后恢复）：

```json
{"v":1,"created_ms":1732800000000,"device":"SM-S938B","packages":["com.a","com.b"],"hidden":["com.c"]}
```

#### `app apply-list <file> --yes`

逐条执行 `disable`（`hidden` 走 `hide`），**跳过**未安装、已被保护、已处于目标状态的包；最后返回:

```json
{"v":1,"ok":true,"data":{"applied":["com.a"],"skipped":[{"package":"com.b","reason":"not installed"}],
 "failed":[{"package":"com.c","reason":"protected"}]}}
```

- 不因单个失败中止整体；每条都发 `app_action` 事件。

#### `app protect <package>` / `app unprotect <package>` / `app protected`

```json
{"v":1,"ok":true,"data":{"package":"com.example.app","protected":true,
  "list":["com.example.app"]}}
```

- 存 `state/app.json` 的 `protected` 数组，与系统无关。
- 被保护的包在 `disable/hide/clear-data/uninstall` 时一律拒绝，**`--force` 也不放行**（保护名单是用户的最终意志）。

#### `app permissions <package>`

```json
{"v":1,"ok":true,"data":{"package":"com.example.app",
  "permissions":[{"name":"android.permission.CAMERA","granted":true,"runtime":true},
                 {"name":"android.permission.INTERNET","granted":true,"runtime":false}]}}
```

只读；解析 `dumpsys package` 的 `runtime permissions:` 与 `requested permissions:` 两段。

### 4.3 `caps` features

| feature | 出现条件 |
| --- | --- |
| `list` | `pm` 或 `cmd package` 可执行 |
| `detail` | `dumpsys` 可执行 |
| `disable` | `pm` 可执行（`disable-user` 可用） |
| `hide` | probe 确认 `pm hide` 可用 |
| `clear_data` | 同 `disable` |
| `uninstall` | 同 `disable` |
| `install_existing` | probe 确认 |
| `export_apk` | `pm path` 可用 |
| `protection` | 永远出现（模块自带保护门） |

模块整体 `unsupported` 仅在「`packages.list` 不可读且 `pm`/`cmd` 都不可用」时出现。

### 4.4 错误与降级

| 情况 | 行为 |
| --- | --- |
| 包不存在 | `invalid_arg: package not installed` |
| 命中保护门 | `invalid_arg` + `detail.reason`，不执行 |
| `pm` 返回非 0 | `io` + `detail.exit_code` 与 stderr 首行（截断 200 字符） |
| 操作后复核失败 | `ok:true` 但 `verified:false`，并记 warning 事件（**不**谎报成功） |
| `du` 超时 | 省略 `data_kb`，其余字段照常 |
| 清单超时 | `io`（不在结果里返回空列表冒充「没有应用」） |

## 5. 安全模型

### 5.1 保护门（顺序即优先级）

1. **平台 UID**：`uid < 10000` → `platform uid`。
2. **固定 denylist**：`android`、`com.android.systemui`、`com.android.phone`、`com.android.telecom`、`com.android.packageinstaller`、`com.android.permissioncontroller`、`io.sysflow` → `system critical package`。
3. **用户保护名单**（`state/app.json`）→ `user protected`，`--force` 无效。
4. **当前默认桌面**（`HOME` 解析结果）→ `current launcher`，需 `--force`。
5. **当前默认输入法**（`settings get secure default_input_method` 的包名）→ `current ime`，需 `--force`。
6. **Settings**（`com.android.settings`）→ `settings app`，需 `--force`。

> 第 3 条与 4/5/6 的区别是刻意的：用户自己写的名单是最终意志；而「当前桌面/输入法」是动态事实，用户可能就是想停用它，所以给 `--force` 出口。

### 5.2 safe mode 与手动动作

`process` 模块的一次性动作不受 safe mode 拦截（协议只拦 `set`）。应用模块同理：手动点按是用户的主动行为。
但 **`app apply-list` 是批量自动动作**，在 safe mode 下拒绝执行（`safe_mode` 错误），避免「设备已经不稳定时还批量冻结」。

### 5.3 风险分级

| 操作 | risk | 可逆性 | UI |
| --- | --- | --- | --- |
| list / get / permissions / export-apk | low | — | 直接 |
| disable / hide | medium | 一键 enable/unhide | 首次提示 |
| install-existing | medium | 再次卸载 | 直接 |
| export-list / apply-list | medium | 手动回滚 | 列表预览 |
| clear-data | **high** | **不可逆** | 输入包名确认 |
| uninstall | **high** | 可重装（仅当前用户） | 输入包名确认 |

## 6. 事件与历史

### 6.1 事件（module `app`，category `action`）

| event_type | severity | metadata | 去重 |
| --- | --- | --- | --- |
| `app_action` | notice（`clear_data`/`uninstall` 用 warning） | `{"op","package","user","before","after","verified","forced"}` | key `app.<op>.<package>`，5 s |

- 每次执行（含跳过/失败）都发一条，失败用 `error` severity + `metadata.reason`。这样事件页能解释「为什么没生效」。
- `apply-list` 每个包一条，另加一条汇总 `app_list_applied`（info，metadata 计数）。
- 事件标签同步加入 `feature/home/EventCopy.kt`，并运行 `python3 tools/check-events.py`。

### 6.2 历史

无。`sample()` 返回 `None`，不产生 `history/app.jsonl`。

### 6.3 缓存（`<data_dir>/state/app.json`）

```json
{"v":1,"ts":1732800000,
 "inventory":[{"package":"com.example.app","uid":10123,"version":"1.2.3","apk_kb":20480,
                "system":false,"disabled":false,"first_install_ms":0,"last_update_ms":0}],
 "disabled":["com.a","com.b"],
 "protected":["com.keep"],
 "list_ms":180}
```

| 数据 | TTL | 说明 |
| --- | --- | --- |
| `inventory` | 60 s | 包清单；`--refresh` 或写操作后立即失效 |
| `disabled` | 60 s | 停用集合；`disable/enable` 后立即更新该项 |
| `protected` | 永久 | 用户名单 |
| 包详情 | 不缓存 | 详情页单独拉取，最多 90 ms |

并发：CLI 是短进程，缓存写入用「临时文件 + rename」原子替换（复用 `sysflow_core::cache` 的既有做法）。

## 7. APK 页面

新增 `feature/app/`：

| 文件 | 职责 |
| --- | --- |
| `AppListScreen.kt` | 搜索框 + 筛选 chips（全部/用户/系统/已停用）+ 排序 + 列表（图标、名称、版本、大小、停用徽标） |
| `AppDetailScreen.kt` | 详情 + 操作区分组（常用 / 高级 / 危险区） |
| `AppViewModel.kt` | 调用 `app list/get/...`，维护缓存与操作后局部刷新 |
| `AppModels.kt` | 本地视图模型（协议模型仍由 Rust 生成，不手写进 Protocol.kt） |

列表性能：

- 分页加载 50 条/页；图标通过 `PackageManager` 异步加载并做内存 LRU（复用 `core/ui/components/AppIdentity.kt`）。
- 包名/名称搜索在本地做（已加载页内），不做全量 IPC 搜索。

详情页结构：

1. 头部：图标、名称、包名、版本、UID、系统/用户、停用徽标。
2. 常用：冻结/启用、从桌面隐藏/恢复、导出 APK。
3. 高级：清除缓存（禁用？见 Q4）、权限列表、数据目录路径。
4. 危险区（红色容器）：清除数据、卸载（需输入包名确认）。

入口：`ModuleHubScreen.kt` 增加「应用管理」卡片（`Icons.Rounded.Apps`）。

刷新策略：列表进入时拉一次 `app list`；操作成功后只就地更新该行状态（不整页重拉）；下拉刷新 = `--refresh`。

## 8. 实施步骤

**Step 0 协议冻结（0.5 d）**：确认 verbs/字段/错误码；`docs/protocol.md` §3.28 占位；不 bump `protocol`。

**Step 1 设备探测（0.5 d）**：`app probe` + §3.1 命令；回填矩阵；确认 `pm hide`、`uninstall --user`、`install-existing` 是否可用。

**Step 2 骨架（0.5 d）**：`sysflow-modules/src/app/{mod.rs,probe.rs,model.rs}`；注册；CLI `app probe`。

**Step 3 清单（1 d）**：`app list` + `state/app.json` 缓存 + 过滤排序 + UID 归并（复用 `batterystats::read_package_uids`）。

**Step 4 详情（1 d）**：`app get` + `app permissions`；`dumpsys package` 解析器（样本驱动）。

**Step 5 动作（1.5 d）**：disable/enable/hide/unhide/install-existing；保护门；`verified` 复核；`app_action` 事件。

**Step 6 危险动作（1 d）**：clear-data/uninstall + `--yes` + 二次确认；`du` 前后对比。

**Step 7 导出（1 d）**：export-apk（含 split）、export-list、apply-list。

**Step 8 APK（2.5 d）**：列表、详情、确认弹窗、hub 卡片、事件标签。

**Step 9 收尾（0.5 d）**：`docs/modules/app.md`、README、`events-catalog.md` 重生成。

合计约 **10.5 人日**。

## 9. 测试与质量门槛

### 9.1 host fake root

```text
data/system/packages.list            # 三行样本：用户应用 / 系统应用 / 共享 UID
system/bin/pm                        # stub：list/path/disable-user/enable/hide/unhide/clear/uninstall/install-existing
system/bin/cmd                       # stub：package list/dump/resolve-activity
system/bin/dumpsys                   # stub：package 详情 fixture
system/bin/settings                  # stub：secure default_input_method
data/user/0/com.example/app/x        # 供 du 使用的真实目录
```

stub 脚本读取环境变量里的 fixture 目录，按参数返回预置文本；失败用例返回 `exit 1` 与 stderr。

### 9.2 单测清单

- [ ] `packages.list` 解析（含共享 UID、缺列、空文件）
- [ ] `cmd package list -f -U` 解析（两种输出格式）
- [ ] `dumpsys package` 解析（versionName/versionCode/targetSdk/installer/flags）
- [ ] 保护门六条各自的命中与 `--force` 放行
- [ ] `verified` 复核：pm 返回 0 但包仍启用 → `verified:false` + warning
- [ ] `--yes` 缺失时 destructive 动作不执行（用 stub 记录调用次数断言）
- [ ] 缓存 TTL、写后失效、原子替换
- [ ] 导出路径与 split 复制（临时目录）
- [ ] `apply-list` 部分失败不中止

### 9.3 质量门槛

```sh
cd core && cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test
./gradlew :app:testDebugUnitTest :app:assembleDebug
python3 tools/check-events.py --check && sh tools/check-protocol.sh
```

## 10. 设备验收清单

1. **清单**：数量与 `pm list packages` 一致；系统/用户筛选正确；停用包有徽标。
2. **详情**：随机 3 个应用与系统「应用信息」页版本号、大小、安装时间一致。
3. **冻结**：冻结一个普通应用 → 桌面图标消失/应用不可启动；重启后仍冻结；启用后恢复。
4. **桌面/输入法保护**：尝试冻结当前桌面，未加 `--force` 被拒绝并给出原因；`--force` 后成功且可恢复。
5. **隐藏**：`app hide` 后桌面不再显示；`unhide` 恢复。
6. **导出**：导出的 base.apk + splits 能被 `apksigner verify` 校验、能用系统安装器安装。
7. **清除数据**：无 `--yes` 被拒；带 `--yes` 后应用回到首次启动状态，事件页有 warning 记录。
8. **卸载/恢复**：`uninstall --user 0` 后应用从桌面消失；`install-existing` 恢复且数据仍在（未加 `-k` 的除外）。
9. **批量**：`export-list` → 手动冻结几个 → `apply-list` 只改动未冻结项，跳过未安装项，输出计数正确。
10. **性能**：`app list` 冷 300 ms / 热 < 20 ms；详情 < 150 ms；页面滚动不掉帧。
11. **事件**：每次操作事件页都有记录，中文标签正确，失败带原因。
12. **safe mode**：开启 safe mode 后 `apply-list` 被拒，单包手动操作仍可用。

## 11. 风险与待决问题

| # | 风险 / 问题 | 影响 | 处置 |
| --- | --- | --- | --- |
| R1 | `pm hide` 在新版 Android 被移除 | 功能缺失 | `probe` 探测，feature 关闭，UI 隐藏 |
| R2 | 停用当前输入法导致无法输入 | 手机暂时不可用 | 保护门第 5 条 + `--force` 明确警告 |
| R3 | 用户停用桌面后黑屏 | 需要恢复手段 | 保护门第 4 条；文档写明「用 KernelSU WebUI 或 adb 恢复」 |
| R4 | `du -s` 在大应用上耗时数秒 | 详情页卡顿 | 限时 2 s；超时省略 `data_kb` |
| R5 | 多用户/工作资料下包重复出现 | 列表混淆 | v1 固定 user 0；`--user` 仅协议层支持 |
| R6 | 系统包卸载后 OTA 升级异常 | 设备状态不一致 | 只做 `--user N` 卸载，永不删除分区文件 |
| Q1 | destructive 动作是否也要在 safe mode 下拦截？ | 语义一致性 | 当前设计：只拦批量 `apply-list`；待用户确认 |
| Q2 | v1 是否要支持 work profile（user 10）？ | 范围 | 建议不做，协议留 `--user` |
| Q3 | 是否需要「停用后同时冻结进程」的联动？ | 体验 | 不需要：`pm disable-user` 已终止该应用进程 |
| Q4 | 是否提供「清除缓存」单独动作？ | 范围 | 候选：`pm trim-caches` 是全局的，逐应用清缓存没有稳定接口，暂不做 |
