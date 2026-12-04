# 网络与防火墙模块开发文档

> 模块 id：`network`｜协议位置：`docs/protocol.md` §3.29｜状态：**P1 遥测已实现**（2026-11-30），P2/P3 设计定稿
> 编写：2026-11-28｜对应 crate：`sysflow-modules/src/network/`
> 相关：`docs/modules/wakelock.md`（AppOps 阻断的成熟范式）、`docs/modules/process.md`（保护门）、`docs/event-system.md`

## 0. 一句话定位

看清设备「连着什么、跑了多少流量」，并可选地控制「哪个应用能联网」。
本模块是三个新模块里**风险最高**的一个，因此拆成 **P1 遥测 → P2 策略 → P3 防火墙** 三阶段，每阶段可独立交付、独立回滚。

## 1. 范围与非目标

### 1.1 三阶段范围

| 阶段 | 内容 | 风险 | 是否可独立上线 |
| --- | --- | --- | --- |
| **P1 遥测** | 接口列表、地址、累计流量、连接类型、TCP 连接数、history、link 事件 | 低 | 是（纯只读） |
| **P2 策略** | Private DNS、Data Saver、TCP 拥塞控制；按 UID 流量排行、连接列表 | 低–中 | 是 |
| **P3 防火墙** | 按应用阻断 Wi-Fi / 移动数据（iptables/nftables owner match） | **高** | 是（默认关闭、显式开启） |

### 1.2 非目标（三阶段都不做）

1. **不做 Wi-Fi 密码查看 / 热点开关 / 代理设置。** 前者涉及凭据，后两者与厂商 ROM 差异大且不属于「资源管理」。
2. **不做 VPN 客户端、不做 DNS 代理服务。** 只切换系统 Private DNS 模式。
3. **不做流量计费统计与套餐配额。** 只展示系统已有的累计/区间数据。
4. **不做抓包。** 与 WebUI/APK 的「纯 UI」定位冲突。
5. **不拦截转发流量。** 防火墙只作用于本机发出（OUTPUT）的流量，不处理热点转发（这是有意为之）。

## 2. 架构定位

| 维度 | 决策 | 理由 |
| --- | --- | --- |
| module id | `network` | 现有模块中无冲突；事件 module id 也用它 |
| 参与 `snapshot` | 是（**只放 `/proc` 纯读项**） | `/proc/net/dev`、`/proc/net/route` 都是单次读，目标 < 3 ms |
| 参与 `history` | 是（300 s） | rx/tx 差值曲线 |
| 参与 drift | **仅 P2/P3 的持久化项** | `tcp_congestion_control`、防火墙规则需要重放；settings 型值（Private DNS、Data Saver）不参与 |
| 参与 boot replay | 与 drift 同集合 | iptables 规则重启即消失，必须重放 |
| `probe()` | 只 `stat` + 读 `/proc/net/dev` | 不 fork；`iptables` 是否存在用 `stat` 判断 |

**关键设计决策 N1：snapshot 只放文件读，一切 fork 都是 verb。**
`snapshot` 每 2 s 一次，`probe()` 每次 `caps`/snapshot 都会跑。因此：
- item 只能来自 `/proc/net/*`、`/sys/class/net/*`、`/proc/sys/net/ipv4/*`；
- `dumpsys connectivity`、`dumpsys netstats`、`cmd netpolicy`、`iptables -S` 一律是 verb，自带 60 s 磁盘缓存。

**关键设计决策 N2：settings 型值不持久化，防火墙规则必须持久化。**
- Private DNS（`settings global private_dns_*`）与 Data Saver（netpolicy）由 Android 自己保存 → SysFlow 不复制、不 drift、不重放（与 display 模块的 D1 同理）。
- `tcp_congestion_control` 写在 `/proc/sys/net/ipv4/`，**重启即失效** → 必须 persist + boot replay + drift。
- iptables 规则同样**重启即消失** → 必须 persist + boot replay + drift 重放。

**关键设计决策 N3：防火墙默认关闭，且只能在显式开启后生效。**
`network.firewall.enabled` 默认 `false`；开启需要 APK 输入确认（或 CLI `--yes`）。规则集为空时视为关闭。任何一步失败都要回滚到「无规则」而不是半套规则。

## 3. 数据来源矩阵（待测）

| 能力 | 首选来源 | 回退 | 失败表现 | 观察值 |
| --- | --- | --- | --- | --- |
| 接口与状态 | `/sys/class/net/<if>/{operstate,carrier,mtu,address,speed}` | 无 | 该接口字段省略 | 待测 |
| 累计流量 | `/proc/net/dev`（第 1、9 列） | 无 | rx/tx 省略，`counters` feature 消失 | 待测 |
| 默认路由 / 链路类型 | `/proc/net/route`（dest 00000000） | `/proc/net/ipv6_route` | `link:"unknown"` | 待测 |
| 接口地址 | `ip -o addr show`（toybox） | `/proc/net/if_inet6`（仅 v6） | `addresses` 省略 | 待测 |
| TCP 连接数 / 列表 | `/proc/net/tcp`、`tcp6`（state 01） | 无 | 项省略 | 待测 |
| socket → 进程 | socket inode → `/proc/*/fd` 反查 | 无 | `package:null` | 待测 |
| 按 UID 流量 | `dumpsys netstats`（60 s 缓存） | netstats protobuf 目录（候选，待测） | `available:false` | 待测 |
| Wi-Fi 状态 / RSSI | `cmd wifi status`（候选） | `/proc/net/wireless` | 省略对应字段 | 待测 |
| Private DNS | `settings get global private_dns_mode` / `private_dns_specifier` | 无 | `dns` feature 消失 | 待测 |
| Data Saver | `cmd netpolicy get restrict-background` | `settings get global data_saver_mode`（候选） | `data_saver` feature 消失 | 待测 |
| TCP 拥塞控制 | `/proc/sys/net/ipv4/tcp_congestion_control` + `tcp_available_congestion_control` | 无 | 项省略 | 待测 |
| 防火墙后端 | `/system/bin/iptables`、`ip6tables`、`nft` | 无 | `firewall` feature 消失 | 待测 |
| 现有规则快照 | `iptables -S` / `ip6tables -S` / `nft list ruleset` | 无 | 防火墙开关只读 | 待测 |

### 3.1 Step 1 探测命令

```sh
sysflow network probe --pretty > /sdcard/network-probe.json
# 探针内部记录（截断保存）：
ls /sys/class/net/
cat /proc/net/dev
cat /proc/net/route
cat /proc/net/tcp | head -5
cat /proc/net/wireless
ip -o addr show
which iptables ip6tables nft; iptables -V
iptables -S | head -40
settings get global private_dns_mode; settings get global private_dns_specifier
cmd netpolicy get restrict-background
dumpsys netstats | head -40
cat /proc/sys/net/ipv4/tcp_available_congestion_control
cat /proc/sys/net/ipv4/tcp_congestion_control
```

**必须回答的问题**

- [x] 接口命名（`wlan0` / `rmnet_data0` / `ccmni0` / `pdp0` / `eth0` / `tun0`）与如何区分 Wi-Fi / 移动数据
      —— 前綴规则成立；45 个接口里只有 6 个活跃（`docs/modules/network.md`〈Device findings〉§1）
- [x] `iptables` 是否存在、版本、`-m owner` 是否可用、默认后端（legacy / nft）
      —— v1.8.11 legacy（v4+v6），无 nft；`-m owner` 旧探针误报不可用（摘录截断），已修，待复跑确认
- [x] `ip6tables` 是否可用；IPv6 是否默认开启 —— 可用；本次默认路由只有 IPv6（findings §2）
- [x] `netd` 是否会在网络切换时清空 filter 表（关键！）
      —— **2026-12-04 实测确认不会**：`SYSFLOW_TEST` 链及 `-m owner --uid-owner 99999 -j RETURN` 规则在 v4/v6 下切网后完整保留，P3 可直接按设计推进。
- [x] `dumpsys netstats` 的单次耗时与输出规模（能否在 800 ms 内解析）—— 19 ms / 363 行 / 15.7 KB
- [x] `cmd netpolicy` 是否存在、`get restrict-background` 输出格式
      —— `Restrict background status: disabled`；`help` 子命令 exit 255
- [x] 是否有 `nettop` / `ss` / `netstat` 可用（决定连接列表的实现）
      —— 不需要：`/proc/net/tcp{,6}` 每行带 uid + inode
- [ ] toybox 是否带 `ip` 子命令
- [x] 蜂窝接口在 Wi-Fi 连接时是否仍然存在（决定「按接口阻断」的可行性）
      —— 是：Wi-Fi 连接时 `rmnet_data1` / `rmnet_data8` 仍在（findings §8），必须用 `-o <iface>` 命中

## 4. 协议设计（§3.29）

### 4.1 schema items

| item | type | scope | risk | persist | unit | 说明 |
| --- | --- | --- | --- | --- | --- | --- |
| `network.rx_kb` | readonly | global | low | false | kB | 所有非 lo 接口累计接收 |
| `network.tx_kb` | readonly | global | low | false | kB | 同上，发送 |
| `network.link` | readonly | global | low | false | — | wifi/mobile/ethernet/vpn/none/unknown，由默认路由接口推断 |
| `network.default_iface` | readonly | global | low | false | — | 默认路由接口名；无默认路由时省略 |
| `network.tcp_established` | readonly | global | low | false | — | `/proc/net/tcp{,6}` 中 state=01 的条数 |
| `network.tcp_congestion_control` | enum | global | low | **true** | — | 选项 = `tcp_available_congestion_control` |
| `network.firewall.enabled` | bool | global | **high** | **true** | — | P3；总开关，关闭即清空自建链 |
| `network.firewall.block_wifi` | bool | app | **high** | **true** | — | P3；`{"com.x": true}` = 阻断该应用 Wi-Fi |
| `network.firewall.block_mobile` | bool | app | **high** | **true** | — | P3；同上，移动数据 |

> `network.firewall.*` 三个 item 只在 `firewall` feature 存在时出现；`block_*` 的值是「每包一个 bool」的 map（与 `wakelock.blocked` 同构），读回是**当前内核规则反解出来的结果**，不是 config 回显。

### 4.2 P1/P2 verbs

#### `network probe`（隐藏）

输出原始探测结果（接口、路由、iptables 后端、netstats 耗时、settings 值）。

#### `network interfaces`

```json
{"v":1,"ok":true,"data":{"elapsed_ms":9,"default_iface":"wlan0","link":"wifi",
 "ifaces":[
  {"name":"wlan0","kind":"wifi","up":true,"carrier":true,"mtu":1500,"mac":"aa:bb:cc:dd:ee:ff",
   "speed_mbps":866,"rx_kb":1048576,"tx_kb":209715,"addresses":["192.168.1.23/24","fe80::1/64"]},
  {"name":"rmnet_data0","kind":"mobile","up":true,"carrier":false,"mtu":1500,
   "rx_kb":0,"tx_kb":0,"addresses":["10.12.34.56/30"]}]}}
```

- `kind` 由接口名前缀 + 是否默认路由推断，**不**调用 `dumpsys`：
  `wlan*|wifi*`→wifi；`rmnet*|ccmni*|pdp*|wwan*`→mobile；`eth*`→ethernet；`tun*|ppp*|wg*`→vpn；其余 unknown。
- `mac` 在 Android 10+ 上 Wi-Fi 常为随机/占位值，**照实输出**，UI 不做解读。
- 单次 < 20 ms；不缓存。

#### `network connections [--limit N] [--budget-ms M]`

```json
{"v":1,"ok":true,"data":{"partial":false,"elapsed_ms":120,"limit":50,
 "connections":[
  {"proto":"tcp","local":"192.168.1.23:51234","remote":"142.250.1.1:443",
   "state":"ESTABLISHED","uid":10123,"package":"com.example.app","pid":8123}]}}
```

- 解析 `/proc/net/tcp{,6}`，把 socket inode 映射到 `/proc/<pid>/fd`（**限时预算**，默认 1200 ms）。
- 只展开 `ESTABLISHED`（state 01）；其余状态只计数。
- 预算耗尽 → `partial:true`，不报错。

#### `network dns` / `network dns set --mode off|opportunistic|hostname [--hostname H]`

```json
{"v":1,"ok":true,"data":{"mode":"hostname","hostname":"dns.example.com",
 "supported_modes":["off","opportunistic","hostname"],"source":"settings"}}
```

- 写入 `settings put global private_dns_mode <mode>`；`--mode hostname` 时同时写 `private_dns_specifier`。
- **事务**：先写 hostname 再写 mode（避免 mode=hostname 但 hostname 为空）；失败回滚两项。
- `--hostname` 校验：非空、无空格与斜杠、长度 ≤ 253。
- 只读路径 60 s 磁盘缓存。

#### `network data-saver` / `network data-saver set on|off`

```json
{"v":1,"ok":true,"data":{"enabled":true,"source":"cmd netpolicy","before":false,"ms":90}}
```

- 首选 `cmd netpolicy set restrict-background true|false`；失败回退 `settings put global data_saver_mode enabled|disabled`（候选，待测）。
- 写后**必须复核**（`cmd netpolicy get restrict-background`），不复核等于「以为设上了」。

#### `network apps [--limit N] [--refresh]`（P2）

```json
{"v":1,"ok":true,"data":{"available":true,"source":"dumpsys netstats","elapsed_ms":220,"cached":false,
 "apps":[{"uid":10123,"package":"com.example.app","rx_kb":102400,"tx_kb":20480,
          "wifi_rx_kb":81920,"wifi_tx_kb":16384,"mobile_rx_kb":20480,"mobile_tx_kb":4096,"share":0.412}]}}
```

- 数据源不可用 → `available:false` + `reason`，**不**用空数组冒充「没有流量」。
- `share` 是占所有应用流量之和的比例，保留 3 位小数。
- 60 s 磁盘缓存（`state/network.json`），`--refresh` 重取。
- UID→包名复用 `sysflow_core::batterystats::read_package_uids`（与 battery/mem/process 同一份）。

### 4.3 P3 firewall verbs

#### `network firewall status`

```json
{"v":1,"ok":true,"data":{
 "enabled":true,"backend":"iptables","ipv6":true,
 "chains":["SYSFLOW_OUT"],"jump_installed":true,
 "rules":{"v4":6,"v6":6,"expected":6},
 "blocked":{"wifi":["com.a"],"mobile":["com.a","com.b"]},
 "last_sync_ms":1732800000000,"synced":true}}
```

#### `network firewall off`

```json
{"v":1,"ok":true,"data":{"enabled":false,"flushed":["SYSFLOW_OUT"],"jump_removed":true,"ms":40}}
```

#### `network firewall resync`

手动强制重建规则（自检/排障）。回包同 `status`，附 `ms`。

> 规则**不**通过独立 verb 设置，而是走 `set {"network.firewall.block_wifi": {...}}`：它们需要持久化、boot 重放与 drift 修复，与 wakelock 的 `wakelock.blocked` 完全同构。

### 4.4 caps features

| feature | 出现条件 |
| --- | --- |
| `interfaces` | `/sys/class/net` 可读 |
| `counters` | `/proc/net/dev` 可读 |
| `link` | `/proc/net/route` 可读 |
| `sockets` | `/proc/net/tcp` 可读 |
| `dns` | `settings` 可执行 |
| `data_saver` | `cmd netpolicy` 可用（或 settings 回退存在） |
| `apps` | `dumpsys` 可执行且 netstats 解析成功过（首次成功后才置位） |
| `firewall` | `iptables`（或 `nft`）存在且 `-m owner` 可用 |
| `tcp_tuning` | `/proc/sys/net/ipv4/tcp_congestion_control` 可读写 |

模块整体 supported = `interfaces` 或 `counters` 至少之一。

### 4.5 错误与降级

| 情况 | 行为 |
| --- | --- |
| 无默认路由（飞行模式） | `link:"none"`，其余项照常 |
| netstats 解析失败 | `network apps` → `available:false` + reason，feature 关闭 10 分钟 |
| iptables 返回非 0 | `io` + stderr 首行；**不**保留半套规则（见 §5.4） |
| 防火墙被外部清空 | drift 检出后重建；重建失败 → error 事件 + `synced:false` |
| 阻断后设备整体断网 | 只可能是保护门失效；`firewall off` 是唯一退路（见 §5.5） |

## 5. 防火墙设计（P3，本文档最关键的一节）

### 5.1 为什么用 owner match

Android 没有公开的「按应用禁用网络」API（Data Saver 的 restrict-background 只约束后台）。同类工具的通用做法是 `iptables -m owner --uid-owner <uid>` 加在 OUTPUT 链上：内核层拦截，DoH、QUIC、私有协议全部覆盖。代价是需要 root，且与 netd 共享 filter 表。

### 5.2 链结构（v4 与 v6 各一套）

```text
filter 表
  OUTPUT  -j SYSFLOW_OUT                      # 只在不存在时插入，永远只有一条
  SYSFLOW_OUT                                 # 自建链，全部规则在这里
    -m owner --uid-owner 10123 -o wlan0 -j REJECT       # 只断 Wi-Fi
    -m owner --uid-owner 10124 -o rmnet_data0 -j REJECT # 只断移动数据
    -m owner --uid-owner 10125 -j REJECT                # 全断
```

- **不碰 netd 的链**（`fw_*`、`oem_*`、nat 表），只在自己的链里增删。
- 每次同步 = `-F SYSFLOW_OUT` + 重新 `-A` 全部规则（毫秒级），**不做增量 diff**：规则数量是个位数到几十条，全量重建的复杂度远低于增量 diff。
- 全量重建期间有毫秒级窗口规则为空 → 可接受（短暂放行，不是安全漏洞）。

### 5.3 接口分类与「按传输类型阻断」

`-o` 不支持通配符，所以必须把「Wi-Fi」和「移动数据」映射到**具体接口名**：

1. 从 `/sys/class/net` 枚举接口，按 §4.2 的命名规则分类；
2. Wi-Fi 规则用当前所有 wlan 接口；移动数据规则用当前所有 rmnet/ccmni/pdp 接口；
3. **接口集合变化时**（插卡、开热点、VPN 起停）重新生成规则——由 drift 每 tick 的轻量比较（读 `/sys/class/net` + 一次 `iptables -S` 计数）触发；
4. 生成时某类接口不存在 → 该类别规则**记为 `pending`**，接口出现后补上（状态文件存 `iface_hash`）。

> 已知限制（必须写进 UI）：VPN 接口上的流量、Wi-Fi 与蜂窝并存时的路由选择、双卡分卡阻断都不在 v1 范围。

### 5.4 保护门与整次回滚

1. `uid < 10000`（系统与内核）→ 拒绝。
2. 固定 denylist：`io.sysflow`（自身，避免把自己锁死）、当前默认桌面/输入法（被断网可能弹不出恢复入口）→ 拒绝。
3. 用户保护名单（`state/network.json` 的 `protected`）→ 拒绝，`--force` 无效。
4. 任何一条规则生成失败 → **整次同步失败**：回滚到上一个已验证的规则集（内存中的字符串快照）；再失败则 `firewall off`。

> 规则字符串先完整生成到内存并逐条校验（uid ∈ 10000..=99999、接口名匹配 `^[a-z0-9_.-]+$`、目标链固定），校验通过才写内核。

### 5.5 退路与「把自己锁死」的防护

- `sysflow network firewall off` 无条件可用（不检查 safe mode、不检查规则集）。
- APK 防火墙页常驻「立即全部关闭」按钮，确认弹窗写明它不需要网络即可执行（APK 走 root shell）。
- 开机重放失败**不阻断开机**：`apply-boot` 记 error 事件并把 `enabled` 置 false，等用户手动再开。网络配置错误不该让设备落入不确定状态。
- 误阻断时可在 APK 或 KernelSU WebUI 救援控制台执行 `sysflow network firewall off`。WebUI 只增加「网络规则重置」这一个入口，**不**加防火墙编辑界面。

### 5.6 与 netd 的共存（必须实测）

netd 在网络切换、VPN 起停、防火墙策略变更时会重建自己的链。两种可能：

| 观察 | 结论 | 处置 |
| --- | --- | --- |
| netd 只动自己的链 | 我们的链安全 | 按设计重放即可 |
| netd 会 flush 整个 filter 表 | 我们的链会被清空 | drift 每 tick 用 `iptables -C OUTPUT -j SYSFLOW_OUT` 检查，缺了就重建；link 变化事件后立即同步一次 |

**Step 7 的第一件事就是验证这件事**，结论写进 `docs/modules/network.md`。

## 6. 历史与事件

### 6.1 history（`history/network.jsonl`，300 s）

| series | 单位 | 来源 |
| --- | --- | --- |
| `rx_kb` / `tx_kb` | kB | `/proc/net/dev` 差值 ÷ 实测间隔 |
| `tcp_established` | — | `/proc/net/tcp{,6}` 计数 |

首个样本（或计数器回绕）省略差值字段，不写 0。

### 6.2 events（module `network`）

| category | event_type | severity | 触发 | 去重 |
| --- | --- | --- | --- | --- |
| `network` | `network_link_changed` | notice | 默认路由接口或 link 类型变化 | key `network.link`，30 s |
| `network` | `network_dns_changed` | notice | Private DNS 模式/主机名变化 | key `network.dns`，30 s |
| `network` | `network_data_saver_changed` | info | Data Saver 开关变化 | key `network.data_saver`，30 s |
| `network` | `network_firewall_applied` | warning | 规则集成功同步（含首次开启） | key `network.fw.sync`，60 s |
| `network` | `network_firewall_failed` | error | 同步失败并已回滚 | 不去重 |
| `network` | `network_firewall_disabled` | notice | 用户关闭或失败回退 | key `network.fw.off`，60 s |

- 全部由模块在 `sample()` / `apply` / verb 内发出。
- 中文标签同步进 `EventCopy.kt`，重跑 `tools/check-events.py`。

## 7. APK 页面

新增 `feature/network/`：

| 文件 | 职责 |
| --- | --- |
| `NetworkScreen.kt` | 概览：链路类型、接口、累计流量、TCP 连接数、DNS 卡、Data Saver 卡、防火墙入口 |
| `NetworkAppsScreen.kt` | 按 UID 流量排行（可复用 `BatteryRankingScreen` 的结构） |
| `NetworkConnectionsScreen.kt` | 当前连接列表（P2，可折叠） |
| `FirewallScreen.kt` | P3：总开关 + 每应用两列开关 + 危险提示 + 「立即全部关闭」 |
| `NetworkViewModel.kt` | 轮询、缓存、错误提示 |
| `NetworkModels.kt` | 本地视图模型（协议模型仍由 Rust 生成） |

交互要点：

- 防火墙页顶部常驻警告条：「内核级阻断，可能导致应用异常；随时可一键关闭」。
- 每应用开关分「Wi-Fi / 移动数据」两列；被保护的应用显示锁图标且不可点击。
- 流量排行点击进入应用详情（复用 app 模块详情页；未实现时显示包名与 UID）。
- 概览页 5 s 轮询；连接列表与流量排行只在进入页面时拉一次（`--refresh` 手动刷新）。

## 8. 实施步骤

### P1 遥测（Step 0–3，约 3.5 人日）

> **Step 1 真机探测（2026-12-04）**：`network probe` 已在参考机型跑过一次，输出 42.7 KB，结论与遗留项见
> `docs/modules/network.md`〈Device findings〉。本次反推出两个探针缺陷并已修复：`-m owner` 只查 20 行摘录
> （误报不可用，改为检索完整 stdout 并记录命中行）、netstats 只留头部摘录（新增 `uid_lines` 采样供 Step 6
> 确定格式）。Wi-Fi 探测时关闭，需在 Wi-Fi 连接状态复跑一次。
>
> **交付记录（2026-11-30）**：Step 0（协议冻结）、Step 2（骨架 + `network probe`）、Step 3（只读项、
> `network interfaces`、history、link 事件、APK 概览页）已完成并通过 host 假根单测；Step 1（真机探测）
> 的代码已就绪（`network probe` 覆盖 §3.1 全部命令），矩阵待真机回填到 `docs/modules/network.md`。

- **Step 0** 协议冻结：确认 items/verbs/features/events；`protocol.md` §3.29 占位；不 bump `protocol`。
- **Step 1** 真机探测：`network probe` + §3.1 命令；回填 §3 矩阵；**重点确认 iptables 与 netd 共存行为**（提前为 P3 排雷）。
- **Step 2** 骨架：`network/{mod.rs,probe.rs,ifaces.rs,route.rs}`；注册；`network probe`。
- **Step 3** 只读项 + `network interfaces` + history/事件 + APK 概览页。

### P2 策略（Step 4–6，约 4 人日）

> **交付记录（2026-12-03）**：Step 4（`network dns`）已完成并主机测试通过：`dns.rs` 的冷读、
> 60 s 磁盘缓存、`settings` 两键事务（先 specifier 后 mode，失败回滚/删键）、冷读回 `mismatch`、
> hostname 校验、`network_dns_changed` 事件、`dns` caps feature 与 CLI `network dns set`。
> APK 网络页新增「私有 DNS」卡（模式 chips + 主机名输入 + mismatch 提示），6 条模型单测。
> 10 条 DNS 单测 + caps 门控单测；真机待办：确认 `settings get global private_dns_mode` 在本 ROM
> 的默认值（`null` 还是 `opportunistic`）并回填 `docs/modules/network.md`。
> Step 6（apps/connections）未开始。

- **Step 4** `network dns` 读写（事务 + 复核 + 缓存）。
- **Step 5** `network data-saver` 读写（netpolicy 优先、settings 回退、复核）。
  **交付记录（2026-12-03）**：`data_saver.rs` 已落地——`cmd netpolicy get|set restrict-background`
  优先、`settings data_saver_mode` 回退，写后冷读回复核（`mismatch`）、60 s 缓存、`data_saver`
  caps feature、`network_data_saver_changed` 事件、CLI `network data-saver [set on|off]`，APK 网络页
  增加 Data Saver 开关卡（显示后端与 mismatch）。9 条单测 + 3 条模型单测 + 1 条 caps 门控用例。
  真机待办：确认本 ROM 的 `cmd netpolicy` 输出格式与 `data_saver_mode` 是否真正生效（`network probe`
  已能报告两者）。
- **Step 6** `network apps`（netstats 解析 + 60 s 缓存 + 排行页）与 `network connections`（inode 反查 + 预算）。
  > 另：`network.link` 的多网问题已定位并处理——`ip rule` 是 fwmark/uid 规则、无 `main` lookup，
> `network interfaces` 增加 `egress`（`ip route get`）作为权威当前链路；Wi-Fi 下实测 `dev wlan0`。
>
> **真机结论（2026-12-04）**：本 ROM 的 `dumpsys netstats` 没有 per-UID 字节段（只有接口/网络级
  `Xt stats` 与 UID 计数），因此 `network apps` 按 §4.5 返回 `available:false` + reason，`apps`
  feature 不出现；Step 6 先做 `network connections`（`/proc/net/tcp{,6}` 每行有 uid + inode）。
>
> **交付记录（2026-12-04）**：`network connections`（Step 6）已落地并主机测试通过——`connections.rs`
> 展开 `/proc/net/tcp{,6}` 的 `ESTABLISHED` 连接并按 `--budget-ms`（默认 1200 ms）限时扫描
> `/proc/<pid>/fd` 反查 PID 与包名（复用 `process::packages`），超预算返回 `partial: true`；
> CLI `network connections [--limit N] [--budget-ms M]` 与 APK `NetworkConnectionsScreen.kt`
> （概览页「查看活动连接」入口）均已接入。

### P3 防火墙（Step 7–9，约 5.5 人日）

- **Step 7** 规则引擎（纯函数 `(blocked, ifaces, backend) -> Vec<Rule>`）+ 单测。**不写内核**，先把字符串生成与保护门做到可单测。
  **交付记录（2026-12-04）**：`firewall.rs` 已落地纯函数规则引擎（`build_plan` / `validate_target` /
  `parse_chain_rules`）与 4 条单测，覆盖 Wi-Fi/移动数据/全断/多接口/`pending`、UID 范围与保护门、
  `iptables -S SYSFLOW_OUT` 反解。
- **Step 8** 后端执行：iptables/ip6tables 同步、校验、回滚、drift 重放、事件。
  **交付记录（2026-12-04）**：`firewall_exec.rs`、`network_firewall.rs`（`network firewall status|off|resync`）、
  `NetworkModule::{probe,schema,collect_with_runner,apply_with,drift_with,sanitize_boot,reset}`
  已落地；支持 v4/v6 同步、冷读回核对、失败回滚到上一规则快照（回滚失败则退回 `off`）、
  `network_firewall_{applied,failed,disabled}` 事件与 `EventCopy.kt` 中文标签，5 条 stub 单测全绿。
- **Step 9** APK 防火墙页 + 危险提示 + 一键关闭 + 救援控制台入口。
  **交付记录（2026-12-04）**：`FirewallScreen.kt`（顶部永久危险提示、总开关、无需联网的一键「立即全部关闭」弹窗、
  每应用 Wi-Fi/移动数据双列开关与受保护应用锁定）、`NetworkScreen.kt` 入口卡、`NetworkModelsTest.kt` 单测、
  以及 KernelSU WebUI（`module/webroot/{index.html,app.js}`）「网络规则重置」按钮均已落地。

合计约 **13 人日**（P3 可在 P1/P2 上线后再评估是否投入）。

## 9. 测试与质量门槛

### 9.1 host fake root

```text
proc/net/dev           # 三个接口 + lo
proc/net/route         # 一条默认路由（wlan0）+ 一条非默认
proc/net/tcp           # 两条 ESTABLISHED + 一条 TIME_WAIT
proc/net/tcp6          # 一条
proc/net/wireless
sys/class/net/wlan0/{operstate,mtu,address,speed,carrier}
sys/class/net/rmnet_data0/...
sys/class/net/lo/...
sys/net/ipv4/tcp_congestion_control            # "cubic
"
sys/net/ipv4/tcp_available_congestion_control  # "reno cubic bbr
"
system/bin/settings                            # stub，记录调用
system/bin/cmd                                 # stub（netpolicy / wifi / package）
system/bin/dumpsys                             # stub（netstats fixture）
system/bin/iptables / ip6tables                # stub：把 argv 追加写入 $STATE/calls.log，-S 输出既有规则
```

- iptables stub 必须能模拟失败（`exit 1`）与「静默不改」（返回 0 但 `-S` 内容不变），用于验证回滚与 `verified` 逻辑。
- 规则引擎是纯函数，**不依赖** stub 即可覆盖 90% 用例。

### 9.2 单测清单

- [ ] `/proc/net/dev` 解析（lo、多接口、回绕）
- [ ] `/proc/net/route` 默认路由识别（多条默认路由、无默认路由）
- [ ] 接口分类（wlan/rmnet/ccmni/eth/tun/未知）
- [ ] `/proc/net/tcp` 十六进制地址/端口解析、状态过滤
- [ ] netstats 解析器（真实样本 3 份）
- [ ] 规则生成：只断 Wi-Fi / 只断移动 / 全断 / 多接口 / 接口缺失 → pending
- [ ] 保护门：uid < 10000、denylist、用户保护
- [ ] 同步失败 → 回滚到上一规则集；再失败 → off
- [ ] `iptables -C` 检查后的重建（模拟 netd flush）
- [ ] `network firewall off` 在任何状态下都成功
- [ ] 缓存 TTL 与原子写

### 9.3 质量门槛

```sh
cd core && cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test
./gradlew :app:testDebugUnitTest :app:assembleDebug
python3 tools/check-events.py --check && sh tools/check-protocol.sh
```

## 10. 设备验收清单

### P1

1. `network interfaces` 与实际 `ip addr` 一致；link 在 Wi-Fi/移动数据/飞行模式切换下正确。
2. rx/tx 与 `/proc/net/dev` 手动读数一致；下载 100 MB 后增量合理。
3. snapshot 中 network 段耗时 < 3 ms。
4. 断网/连网后出现一条 `network_link_changed` 事件。

### P2

5. Private DNS 三种模式切换后，系统设置页显示一致；重启后保留（Android 自己保存）。
6. Data Saver 开关与系统「流量节省程序」一致；关闭后后台数据恢复。
7. 流量排行前 5 名与系统「数据使用」页对比，量级一致（不要求逐字节相同）。
8. 连接列表能显示包名，预算内完成（< 1.5 s），超预算时 `partial:true`。

### P3（必须逐条做，做不完不上线）

9. 开启防火墙 → `iptables -S SYSFLOW_OUT` 与 `network firewall status` 一致。
10. 阻断测试应用的 Wi-Fi（保留移动数据）→ Wi-Fi 下不可联网，切移动数据可联网。
11. 阻断移动数据（保留 Wi-Fi）→ 反之成立。
12. 全断 → 该应用完全无网，且**其它应用与系统服务不受影响**。
13. **netd 共存**：开关飞行模式、切 Wi-Fi、启停 VPN 后规则仍在；被清掉后 drift 自动重建（< 20 s）。
14. 重启 → 规则自动恢复；恢复失败 → `enabled` 置 false 且有 error 事件，设备网络正常。
15. `network firewall off` → 规则清空、`iptables -S OUTPUT` 无 jump、联网立即恢复。
16. 保护门：对默认桌面 / uid 1000 应用设置阻断 → 被拒绝并给出原因。
17. 性能：同步一次 < 100 ms；drift 每 tick 额外开销 < 5 ms。

## 11. 风险与待决问题

| # | 风险 / 问题 | 影响 | 处置 |
| --- | --- | --- | --- |
| R1 | 某些机型无 `iptables`（只有 nft 或 eBPF） | P3 不可用 | probe 探测；`firewall` feature 关闭；文档写明支持范围 |
| R2 | netd 清空 filter 表 | 规则失效 | drift 检测 + link 变化即同步（§5.6，Step 7 先验证） |
| R3 | `-o` 接口名不稳定（蜂窝接口名机型差异） | 按类型阻断失效 | 接口前缀分类 + 接口集合变化重算；无法分类时退回「全断」并提示 |
| R4 | 阻断导致应用异常/系统服务异常 | 体验与稳定性 | 保护门 + 一键关闭 + 明确警告；默认关闭 |
| R5 | VPN 场景下 owner match 行为不同 | 阻断不生效或误伤 | v1 明确不支持；VPN 连接时 UI 提示 |
| R6 | `dumpsys netstats` 输出巨大 | 解析卡顿/OOM | 限时 800 ms + 截断；失败即 `available:false` |
| R7 | Private DNS 被 ROM 忽略 | 用户以为设置无效 | 写后复核 + `mismatch` 提示 |
| R8 | 流量统计与系统「数据使用」对不上 | 用户困惑 | UI 注明来源与口径；不承诺逐字节一致 |
| Q1 | P3 是否进 v1 首发？ | 范围 | 建议 P1/P2 先发；P3 待真机验证 netd 共存后再定 |
| Q2 | 是否需要「仅限后台」按应用阻断？ | 范围 | 候选：需写 netpolicy.xml，风险高，v2 再议 |
| Q3 | 双卡分卡阻断 | 范围 | 不做；接口名无法稳定区分卡槽 |
| Q4 | 是否把防火墙状态放进 snapshot？ | 性能 | 不：`iptables -S` 是 fork，只走 verb |

## 12. 与其它模块的边界

| 模块 | 边界 |
| --- | --- |
| `process` | 管进程；本模块管网络。唯一交叉是「某应用的连接」——连接列表只读，提供跳转到 process 详情。 |
| `wakelock` | 唤醒锁里大量 `network` 类唤醒源（rmnet/wlan）**不**在本模块阻断，仍由 wakelock 的 AppOps 处理。 |
| `battery` | `battery apps` 提供每 UID 功耗归因，本模块提供每 UID 流量；两个排行页各自独立，不合并。 |
| `app` | 应用详情页可显示流量摘要（调用单 UID 版本），但不重复实现清单。 |
| `display` | 无交叉。 |

