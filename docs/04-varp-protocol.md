# 04 · VARP 协议规范 v0.1（草案）

> **VARP = VARadio Protocol**
> 一套面向"多用户虚拟无线电"的开放协议：控制、音频、频谱、事件、时间五个平面，
> 传输无关、版本化、可协商、可确定性回放。

状态：**草案（Draft）**。v0.1 冻结前允许破坏性变更；冻结后按 §4.9 的规则演进。

---

## 4.1 设计目标

| # | 目标 | 具体含义 |
|---|---|---|
| G1 | **一条连接，全部功能** | 不需要 RTSP + SIP + WebRTC + 私有 HTTP，一个帧层承载一切 |
| G2 | **传输无关** | 同一套帧可以跑在 WSS / TCP / UDP / QUIC / 进程间 Unix socket 上 |
| G3 | **能力协商** | 新客户端连老服务器、老客户端连新服务器都能降级工作 |
| G4 | **可确定性回放** | 每帧带仿真时间戳；控制事件可重放，DSP 输出逐采样一致 |
| G5 | **多档渲染** | 薄客户端（服务器解调，收 Opus）/ 标准（收 PCM）/ 硬核（收 IQ 自己解调） |
| G6 | **可读可校验** | CBOR + CDDL；第三方照着文档能实现，且有一致性测试套件判定对错 |
| G7 | **可嵌入** | 一段 20 ms 音频的头部开销 < 5%；频谱 512 bin 只要 528 字节 |

### 明确不做的
- 不做通用 RPC 框架（只有一个 `ERROR` 和一组固定消息）
- 不做多媒体容器（不是 RTSP/ROAP）
- 不做浏览器的 peer-to-peer（那是 WebRTC 的事，见 §4.10）

---

## 4.2 分层

```
┌──────────────────────────────────────────────────────────────┐
│  VTP  时间平面   TIME_SYNC · 仿真时钟 · FT8 槽对齐            │
├──────────────────────────────────────────────────────────────┤
│  VCP  控制平面   HELLO/AUTH/RIG_SET/PTT/频段计划/执照         │
├──────────────────────────────────────────────────────────────┤
│  VAP  音频平面   RX_AUDIO / TX_AUDIO / IQ / 表头 / 侧音        │
├──────────────────────────────────────────────────────────────┤
│  VSP  频谱平面   SPECTRUM 帧 / 瀑布图 / 频段图                 │
├──────────────────────────────────────────────────────────────┤
│  VEP  事件平面   presence / spot / QSO / 中继 / 警告           │
└──────────────────────────────────────────────────────────────┘
                    ▼ 统一帧层（24 字节头）
              WSS │ TCP │ UDP+FEC │ QUIC │ IPC
```

---

## 4.3 帧层

### 4.3.1 帧头（固定 24 字节，全部小端）

```
 偏移  长度  字段            说明
 ────  ────  ──────────────  ─────────────────────────────────────────
   0     1   magic           = 0x56 ('V')
   1     1   version         协议主版本，v0.1 恒为 1
   2     2   type            消息类型，见 §4.4；高字节 = 平面
   4     2   flags           位标志，见下
   6     2   stream_id       逻辑流编号（0 = 控制流）
   8     4   seq             每流单调递增，用于丢包检测与防重放
  12     8   sim_time_us     服务器仿真时钟，UTC 微秒（48 位有效）
  20     4   payload_len     负载字节数（不含头）
```

### 4.3.2 flags

| 位 | 名称 | 含义 |
|---|---|---|
| 0x0001 | `COMPRESSED` | 负载是 zstd 压缩 |
| 0x0002 | `DISCONTINUITY` | 流有断点（重连/重渲染），客户端应重置抖动缓冲 |
| 0x0004 | `ACK_REQUIRED` | 需要对端回 `ACK` |
| 0x0008 | `FRAGMENT` | 分片，后续还有 |
| 0x0010 | `LAST_FRAGMENT` | 最后一个分片 |
| 0x0020 | `IDEMPOTENT` | 重发安全（可走不可靠传输） |
| 0x0040 | `MUST_UNDERSTAND` | 若对端不认识此 type，必须断开并报错；否则静默忽略 |
| 0x0080 | `URGENT` | 优先发送（PTT、警告） |

**前向兼容的关键**：默认"不认识就丢弃"，只有置了 `MUST_UNDERSTAND` 才要求必须支持。
这让我们可以随时加新消息而不破坏旧客户端。

### 4.3.3 stream_id 分配

| 范围 | 用途 |
|---|---|
| 0 | 控制流（会话、RIG、事件、时间） |
| 1–15 | 音频流（RX0 / RX1 双 VFO / TX / 侧音） |
| 16–31 | IQ 流 |
| 32–47 | 频谱流 |
| 48–63 | 数据模式流（FT8 解码结果、APRS） |
| 64+ | 保留给扩展 |

编号固定，不需要协商 —— 这让实现非常简单。

---

## 4.4 消息目录

> 方向：`C→S` 客户端到服务器，`S→C` 服务器到客户端，`⇄` 双向。
> `必` 标记 = 合规实现必须支持（一致性等级 1 见 §4.11）。

### 4.4.0 总表

| Type | 名称 | 方向 | 必 | 说明 |
|---|---|---|---|---|
| `0x0101` | `HELLO` | C→S | ✓ | 握手、版本、能力、期望档位 |
| `0x0102` | `WELCOME` | S→C | ✓ | 服务器身份、仿真时钟、限制 |
| `0x0103` | `AUTH` | C→S | ✓ | 令牌 |
| `0x0104` | `AUTH_RESULT` | S→C | ✓ | |
| `0x0105` | `BYE` | ⇄ | ✓ | |
| `0x0106` | `ERROR` | S→C | ✓ | 错误码 + 可恢复性 |
| `0x0107` | `PING` / `0x0108` `PONG` | ⇄ | ✓ | RTT 与时钟同步 |
| `0x0201` | `STATION_DEFINE` | C→S | ✓ | 呼号、执照、位置、天线 |
| `0x0202` | `RIG_SET` | C→S | ✓ | 频率/模式/滤波/AGC/功率…… |
| `0x0203` | `RIG_STATE` | S→C | ✓ | 权威状态回显（含被拒绝的改动） |
| `0x0204` | `PTT` | C→S | ✓ | 按下/松开，带来源 |
| `0x0205` | `VFO_SELECT` | C→S | | A/B、双守听 |
| `0x0206` | `BAND_JOIN` / `0x0207` `BAND_LEAVE` | C→S | ✓ | 加入/离开频段分片 |
| `0x0208` | `BAND_PLAN` | S→C | ✓ | 该频段的计划与我的权限 |
| `0x0210` | `ANTENNA_SET` | C→S | | 切换天线 |
| `0x0211` | `TUNE` | C→S | | 天调动作（产生载波 + SWR 读数） |
| `0x0301` | `RX_AUDIO` | S→C | ✓ | 解调后音频帧 |
| `0x0302` | `TX_AUDIO` | C→S | ✓ | 麦克风/数据音频帧 |
| `0x0303` | `AUDIO_CONFIG` | ⇄ | ✓ | 编解码器、采样率、帧长 |
| `0x0304` | `RX_MIX_INFO` | S→C | | 本帧里有哪些台站（教学/显示用） |
| `0x0305` | `TX_METER` | S→C | | PEP / 平均功率 / SWR / ALC |
| `0x0306` | `SIDETONE` | S→C | | CW 侧音（服务器生成，保证一致） |
| `0x0307` | `RX_IQ` | S→C | | 复数基带（IQ 档） |
| `0x0401` | `SPECTRUM` | S→C | ✓ | 512 bin 功率谱 |
| `0x0402` | `SPECTRUM_CONFIG` | ⇄ | | 起始频率、bin 宽、帧率 |
| `0x0501` | `STATION_JOINED` / `0x0502` `STATION_LEFT` | S→C | | 同频段出入 |
| `0x0503` | `SPOT` | ⇄ | | DX cluster 提示 |
| `0x0504` | `QSO_EVENT` | S→C | | 通联开始/结束（自动检测） |
| `0x0505` | `REPEATER_INFO` | S→C | | 中继参数 |
| `0x0506` | `WARNING` | S→C | | 违规/超时/未识别 |
| `0x0507` | `CHAT_TEXT` | ⇄ | | 文本（可走数据模式发送） |
| `0x0510` | `SCENARIO` | S→C | | 教学场景下发 |
| `0x0601` | `FT8_DECODE_REQ` / `0x0602` `FT8_DECODE_RES` | ⇄ | | 服务器代解码（薄客户端） |
| `0x0603` | `FT8_ENCODE_REQ` / `0x0604` `FT8_ENCODE_RES` | ⇄ | | |
| `0x0605` | `APRS_PACKET` | ⇄ | | AX.25 帧 |
| `0x0701` | `PROP_REPORT` | S→C | | 链路推理详情（"为什么我收不到"） |
| `0x0702` | `BAND_CONDITIONS` | S→C | | MUF / SFI / Kp / 昼夜 |
| `0x0703` | `NOISE_FLOOR` | S→C | | 噪声底及其来源 |
| `0x0704` | `TIME_SYNC` | ⇄ | ✓ | 时钟偏移测量 |
| `0x0801` | `COACH_HINT` | S→C | | 真实 SNR、下一步建议 |
| `0x0802` | `SKILL_SCORE` | S→C | | 抄收准确率、规程得分 |

### 4.4.1 关键消息定义

#### `HELLO` (0x0101, C→S)

```cddl
hello = {
  1: uint,          ; proto_major
  2: uint,          ; proto_minor
  3: tstr,          ; client_name     "varadio-web"
  4: tstr,          ; client_version  "0.1.3"
  5: uint,          ; capabilities    u64 位图，见 §4.5
  6: [+ tstr],      ; transports      ["wss"] / ["wss","udp"]
  7: ? uint,        ; profile         0=THIN 1=STD 2=IQ
  8: ? tstr,        ; locale          "zh-CN"
}
```

#### `WELCOME` (0x0102, S→C)

```cddl
welcome = {
  1: tstr,          ; server_id       "varadio-cn-east-1"
  2: tstr,          ; server_version
  3: uint,          ; proto_major
  4: uint,          ; proto_minor
  5: uint,          ; capabilities    服务器能力
  6: uint,          ; sim_epoch_us    仿真时钟当前值
  7: int,           ; sim_offset_s    仿真时间 − 墙钟（教学"穿越"用，默认 0）
  8: uint,          ; session_id
  9: limits,
}
limits = {
  1: uint,          ; max_bands_per_session
  2: uint,          ; max_tx_power_w
  3: uint,          ; audio_bitrate_max
  4: uint,          ; ptt_min_interval_ms
}
```

#### `RIG_SET` (0x0202, C→S)

字段全部可选（present = 要改的）。服务器回一条 `RIG_STATE` 表示**实际生效**的值
（可能被频段计划或执照权限修正）。

```cddl
rig-set = {
  1:  ? uint,       ; rx_freq_hz
  2:  ? uint,       ; tx_freq_hz
  3:  ? mode,       ; 见 mode 枚举
  4:  ? uint,       ; filter_bw_hz
  5:  ? uint,       ; agc            0=off 1=fast 2=slow
  6:  ? int,        ; rit_hz
  7:  ? int,        ; xit_hz
  8:  ? uint,       ; power_w
  9:  ? bool,       ; split
  10: ? uint,       ; att_db         0/6/12/18
  11: ? bool,       ; preamp
  12: ? uint,       ; nb_level       0..3
  13: ? uint,       ; nr_level       0..10
  14: ? [* uint],   ; notch_hz 列表
  15: ? tstr,       ; antenna_id
  16: ? uint,       ; squelch_pct    0..100
  17: ? uint,       ; ctcss_hz       0 = off
}

mode = &(
  cw: 0, usb: 1, lsb: 2, am: 3, fm: 4, fmn: 5,
  rtty: 6, psk31: 7, ft8: 8, ft4: 9, aprs: 10, dv: 11
)
```

#### `RIG_STATE` (0x0203, S→C)

`RIG_SET` 的镜像 + 权威字段：

```cddl
rig-state = (
  rig-set,
  {
    100: uint,     ; effective_rx_freq_hz  ← 被频段计划夹紧后的值
    101: uint,     ; effective_tx_freq_hz
    102: uint,     ; effective_power_w
    103: uint,     ; privileges 位图（当前执照允许的模式/功率）
    104: ? tstr,   ; rejection_reason  "该子段仅限 CW"
    105: int,      ; s_meter_dbm
    106: uint,     ; snr_db_x10
  }
)
```

#### `RX_AUDIO` (0x0301, S→C)

```
payload:
  u8   codec        0=PCM16 1=OPUS 2=PCM_F32
  u8   channels     1
  u16  sample_rate  8000/12000/16000/24000/48000
  u32  frame_samples
  u32  tx_origin    正在听的主要台站 id（0 = 只有噪声）
  ...  audio bytes
```

> 12 字节头 + 20 ms @ 16 kHz Opus ≈ 60–80 字节。头部开销 < 15%，压缩后可忽略。

#### `RX_MIX_INFO` (0x0304, S→C) —— 这是"仿真"和"语音聊天"的分水岭

```cddl
rx-mix-info = {
  1: uint,                     ; frame_sim_time_us
  2: [* contributor],
}
contributor = {
  1: uint,                     ; station_id
  2: tstr,                     ; callsign
  3: int,                      ; offset_hz   相对我的调谐频率的偏移
  4: int,                      ; level_dbm   在 IF 带宽内的电平
  5: int,                      ; snr_db
  6: uint,                     ; mode
  7: ? uint,                   ; propagation_delay_ms
  8: ? bool,                   ; is_repeater
}
```

用途：
- UI 显示"当前通带内：Q1ABC +12dB、Q2XYZ −3dB"
- 教练模式对比"你以为的 RST"和"真实的 SNR"
- 盲抄训练（把这个信息藏起来）

#### `SPECTRUM` (0x0401, S→C)

```
payload:
  u64  freq_start_hz
  u16  bin_width_hz       (最低 10 Hz)
  u16  bin_count          (默认 512)
  i16  base_dbm           (量化基准)
  u8   bins[bin_count]    (0..255 表示 base_dbm + 0..63.5 dB，步进 0.25 dB)
```
= 16 + 512 = 528 字节/帧，20 fps → 10.5 kB/s。

#### `PROP_REPORT` (0x0701, S→C) —— 可解释性

```cddl
prop-report = {
  1: uint,     ; peer_station_id
  2: int,      ; total_loss_db
  3: int,      ; fspl_db
  4: int,      ; d_region_absorption_db
  5: uint,     ; hop_count
  6: int,      ; takeoff_angle_deg_x10
  7: uint,     ; muf_mhz_x100
  8: int,      ; fade_db
  9: int,      ; noise_floor_dbm
  10: int,     ; predicted_snr_db
  11: uint,    ; confidence  0..100
}
```

> 用户点一下"我听不到你"，就能看到：
> "路径 3200 km，MUF 18.4 MHz，你在 21.3 MHz —— 已穿透电离层，无天波。"
> 这就是"教具"和"游戏"的区别。

---

## 4.5 能力协商

64 位位图。`HELLO.capabilities & WELCOME.capabilities` 为双方共同支持的能力，
取交集后使用。未协商的能力一律视为不支持。

| 位 | 名称 | 含义 |
|---|---|---|
| 0 | `OPUS` | 支持 Opus 音频 |
| 1 | `PCM16` | 支持原始 PCM16 |
| 2 | `OPUS_FEC` | 支持 Opus 带内 FEC |
| 3 | `IQ_12K` | 支持 12 kHz 复基带 |
| 4 | `IQ_48K` | 支持 48 kHz 复基带 |
| 5 | `SPECTRUM` | 支持频谱帧 |
| 6 | `MIX_INFO` | 支持混音成分信息 |
| 7 | `PROP_REPORT` | 支持传播推理 |
| 8 | `FT8_SVC` | 接受服务器代解码 FT8 |
| 9 | `TEXT_KEYER` | 文本 → CW 编码 |
| 10 | `COACH` | 教练模式 |
| 11 | `EXAM` | 考试模块 |
| 12 | `DUAL_VFO` | 双 VFO 双流 |
| 13 | `SATELLITE` | 卫星模式 |
| 14 | `UDP_AUDIO` | 音频可走 UDP+FEC |
| 15 | `REPLAY` | 支持场景回放 |
| 16 | `RECORD` | 支持 IQ 录制 |
| 17–63 | 保留 | 必须为 0 |

扩展能力用 `EXT_CAPS`（type 0x01FF）携带 TLV，避免位图耗尽。

---

## 4.6 传输映射

### 4.6.1 WSS（默认）

- 一条 WebSocket 连接，binary 消息
- **批处理**：一个 WS 消息可以包含多帧，前缀 `u16 frame_count`
- 控制帧走 stream 0；音频帧走 stream 1..N —— 复用一条连接，避免多连接握手
- 心跳：无数据时每 5 s 发 `PING`
- 优点：443 端口、穿所有代理、浏览器原生、NAT 无问题

### 4.6.2 TCP

帧直接串联（`payload_len` 已够做分帧），无批处理前缀。

### 4.6.3 UDP + FEC（低延迟可选档）

- 一个数据报 = 一个帧（不跨帧）
- 每 10 个音频帧后跟 1 个 XOR 校验帧（可容忍单丢包）
- 序号连续，客户端用 `seq` 检测丢包 → 请求重传或补静音
- 只有 `IDEMPOTENT` 标志的帧允许走 UDP

### 4.6.4 QUIC（后续）

天然多路复用 + 0-RTT + 更好的丢包恢复。协议层不变，只换传输适配器。

### 4.6.5 进程内 IPC

`varactld` 与本地客户端用 Unix socket / Windows 命名管道跑同一套帧，零序列化开销差异。

---

## 4.7 时间与同步

**这是协议里第二个容易做错的地方**（第一个是音频时钟）。

### 4.7.1 双时钟

- `sim_time_us`：仿真时钟，UTC 微秒。所有物理计算、衰落相位、FT8 槽对齐都用它。
- `server_wall_clock`：真实墙钟，只用于日志。

正常情况下 `sim_time = wall_clock`。教学场景可以让仿真时间偏移（"现在切换到当地午夜"），
此时 `WELCOME.sim_offset_s` 告诉客户端偏移量，UI 显示"场景时间 22:00 LOCAL"。

### 4.7.2 时钟同步（NTP-lite）

```
C → S : PING  { t0 }                      (t0 = 客户端单调时钟)
S → C : PONG  { t0, t1 }                  (t1 = 服务器 sim_time_us)
C     : rtt = now - t0
        offset = t1 + rtt/2 - now
```
取最近 8 次里 RTT 最小的一次作为估计。要求 `|offset| < 50 ms` 才允许用 FT8 服务
（FT8 的 15 s 槽需要 ±1 s，但解码算法需要 ±100 ms 才不掉性能）。

### 4.7.3 音频时钟

- 音频帧不用墙钟，用 `sim_time_us` 打点
- 客户端抖动缓冲目标 40–60 ms，自适应
- 收到 `DISCONTINUITY` 标志 → 立刻重置缓冲（宁可咔一声，不要越拖越久）

---

## 4.8 安全与滥用防护

| 面 | 措施 |
|---|---|
| 传输 | 仅 TLS 1.3 / WSS；UDP 档用 DTLS 或应用层 AEAD |
| 认证 | `AUTH` 携带 JWT（短期 15 min + refresh）；游客令牌只能收不能发 |
| 防重放 | `seq` 单调 + 时间窗 30 s；服务端滑动窗口 |
| 防刷屏 | `ptt_min_interval_ms`（默认 300 ms）、每分钟最大 PTT 次数 |
| 防霸频 | 同频段连续发射 > 180 s 触发 `WARNING`；管理员可 `TX_INHIBIT` |
| 防录音外泄 | 音频不落盘（除显式开启的 IQ 录制与教学录制） |
| 呼号冒用 | 默认 `Q` 前缀（ITU 未分配）；真实呼号需 LoTW/QRZ 签名校验 |
| 内容 | 音频不做自动审查（成本与误判），靠举报 + 回放取证 |

### 4.8.1 为什么"干扰"也要模拟

真实的业余无线电里存在干扰和违规操作。完全净化会让训练失真。
设计：干扰是**受控的教学事件**（`SCENARIO` 里显式编排），
而不是任意用户可以随时对别人做的破坏。用户间可以"抢频"（真实世界里也会发生），
但不能持续压住一个频段。

---

## 4.9 版本演进

- **主版本**（`version` 字节）：不兼容变更。不同主版本必须拒绝连接。
- **次版本**：只增不改。新增消息必须置 `MUST_UNDERSTAND = 0`；新增字段用新整数键。
- **字段编号**：CBOR map 的整数键永不复用。删除的字段编号进入"墓碑表"。
- **枚举**：只追加，不重排、不删值。
- **`MUST_UNDERSTAND`**：核心消息（HELLO/WELCOME/AUTH/RIG_SET/RIG_STATE/PTT/RX_AUDIO/
  TX_AUDIO/TIME_SYNC）置位；其余不置位。

---

## 4.10 为什么不用现成的协议

| 候选 | 为什么不用 |
|---|---|
| **TCI** | 面向 1 主机 1 电台的远程控制，没有多用户、没有传播模型、没有事件/训练语义；但**我们会做 TCI 适配器**让 SunSDR 生态能用 |
| **rigctld** | 只做 CAT 控制，没有音频；**但我们会做 rigctld 兼容层**，这是互通的关键 |
| **SIP / RTP** | 为 1:1 通话设计，没有"广播频谱"和"多信号叠加"的语义；引入巨大复杂度 |
| **WebRTC** | 音视频会议模型（每个 peer 一条 track），不适合"一个频段 N 个发射机混合给 M 个收听者"；且 WebRTC 无法表达 IQ。**M4 后作为可选传输适配器**（借它的 AEC 和抖动缓冲） |
| **MQTT / AMQP** | 消息总线，不是实时音频协议；延迟不可控 |
| **Hamlib / rigctl** | 同 rigctld |
| **自定义 JSON over WS** | 音频开销太大（base64 膨胀 33%），频谱 512 bin 变 6 kB |

**结论**：需要一套新协议，但要**主动与既有生态对接**（TCI、rigctld、虚拟声卡、IQ 流），
而不是造一个孤岛。

---

## 4.11 一致性等级

| 等级 | 名称 | 必须实现 | 用途 |
|---|---|---|---|
| **L1** | 收听端 | HELLO, WELCOME, AUTH, STATION_DEFINE, BAND_JOIN, RIG_SET, RIG_STATE, RX_AUDIO, SPECTRUM, PING/PONG, TIME_SYNC, ERROR | 只听的 Web 客户端、监控面板 |
| **L2** | 完整收发 | L1 + PTT, TX_AUDIO, TX_METER, AUDIO_CONFIG | 完整射频客户端 |
| **L3** | 教学/分析 | L2 + RX_MIX_INFO, PROP_REPORT, COACH_HINT, SCENARIO, RECORD | 教练端、教师端 |
| **L4** | 服务器 | 全部 + 分片侧行为（频段计划校验、限流、事件广播） | 自建服务器 |

`proto/conformance/` 里为每个等级提供**金标准抓包**（pcap）和断言脚本：
实现者拿自己的客户端连测试服务器，跑一遍，全绿即为合规。

---

## 4.12 完整会话示例

一次最小可用的收听会话（WSS，十六进制摘要）：

```
# 1. 客户端 → 服务器 HELLO
56 01 01 01 00 00 00 00 00 00 00 00 00 00 00 00 7A 12 00 00 2B 00 00 00
└magic┘└ver┘└type┘└flags┘└str┘└──seq──┘└────sim_time_us────┘└payload_len┘
payload (43 B) = {
  1: 1, 2: 0,                          # proto 1.0
  3: "varadio-web", 4: "0.1.0",
  5: 0x000000000000007F,               # OPUS|PCM16|SPECTRUM|MIX_INFO|PROP|DUAL_VFO|UDP
  6: ["wss"], 7: 1, 8: "zh-CN"
}

# 2. 服务器 → 客户端 WELCOME（含 sim_epoch、limits、能力）
# 3. 客户端 → 服务器 AUTH { jwt }
# 4. 服务器 → 客户端 AUTH_RESULT { ok, user_id, callsign_policy }
# 5. 客户端 → 服务器 STATION_DEFINE { callsign:"Q1ABC", license:"general",
#                                     lat:31.23, lon:121.47, antenna:"dipole40" }
# 6. 客户端 → 服务器 BAND_JOIN { band:"40m" }
# 7. 服务器 → 客户端 BAND_PLAN { segments:[...], my_privileges:{...} }
# 8. 客户端 → 服务器 RIG_SET { rx_freq:7_030_000, mode:cw, filter_bw_hz:500 }
# 9. 服务器 → 客户端 RIG_STATE { ..., s_meter_dbm:-118 }
# 10. 服务器 → 客户端 SPECTRUM (每 50 ms)
# 11. 服务器 → 客户端 RX_AUDIO (每 20 ms, stream 1)
#     ——此时用户听到 7.030 上的 CW 和 500 Hz 带宽内的噪声
```

---

## 4.13 权威 CDDL

完整 schema 在 `proto/varp.cddl`（M0 交付）。片段：

```cddl
; ==== VARP v0.1 负载定义（帧头见 §4.3，为固定 24 字节小端结构）====

varp-payload = hello / welcome / auth / auth-result / error
             / station-define / rig-set / rig-state / ptt
             / rx-audio-hdr / tx-audio-hdr / audio-config
             / rx-mix-info / tx-meter / spectrum-hdr
             / prop-report / band-conditions / time-sync
             / coach-hint / warning / spot

hello = {
  1: uint, 2: uint, 3: tstr, 4: tstr,
  5: uint,             ; capabilities
  6: [+ tstr],         ; transports
  7: ? uint,           ; profile
  8: ? tstr,           ; locale
}

station-define = {
  1: tstr,             ; callsign  ^[A-Z0-9]{3,10}$
  2: tstr,             ; license   "novice"|"general"|"extra"|...
  3: tstr,             ; region    "IARU-R3"
  4: float32,          ; lat  -90..90
  5: float32,          ; lon -180..180
  6: tstr,             ; antenna_id
  7: ? uint,           ; max_power_w
  8: ? tstr,           ; qth
}

ptt = {
  1: bool,             ; on
  2: uint,             ; source 0=mic 1=cw 2=data 3=tune
  3: ? uint,           ; tx_freq_hz  (split 时才需要)
}

audio-config = {
  1: uint,             ; codec 0=PCM16 1=OPUS
  2: uint,             ; sample_rate
  3: uint,             ; frame_ms  10|20|40
  4: uint,             ; bitrate_bps
  5: ? uint,           ; jitter_target_ms
}

error = {
  1: uint,             ; code 见下表
  2: tstr,             ; message
  3: bool,             ; recoverable
  4: ? tstr,           ; detail
}

; 错误码
; 1001 PROTO_MISMATCH      主版本不符
; 1002 CAP_MISSING         缺少必需能力
; 1003 AUTH_FAILED
; 2001 BAND_UNKNOWN
; 2002 NO_PRIVILEGE        执照不允许
; 2003 FREQ_OUT_OF_BAND
; 2004 POWER_EXCEEDED
; 3001 PTT_RATE_LIMITED
; 3002 TX_INHIBITED        被管理员禁发
; 4001 SHARD_UNAVAILABLE
; 4002 OVER_CAPACITY
```

---

## 4.14 待定问题（v0.1 冻结前必须定）

1. **音频是否允许 `stream_id` 多路并行**（双 VFO 同时听）—— 会显著增加带宽，建议默认关闭
2. **`RX_MIX_INFO` 是否泄露过多信息**（"谁在发射" = 作弊？）—— 建议默认关，教练模式开
3. **频谱帧的压缩**：512 bin 是否够？宽频段（10 米 1.7 MHz）需要 4096 bin 吗？
4. **CBOR 的确定性编码**：需要规范 map 键序（用 canonical CBOR）以保证回放哈希一致
5. **是否要一个 `PATCH` 式的部分 `RIG_STATE`** —— 现在全量回显，开销 100 B/次，可接受
6. **UDP 档的 AEAD 密钥派生** —— 从 WSS 会话导出，需要写清楚
