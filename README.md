# VARadio

**在云端运行的一台"虚拟地球 + 虚拟电离层 + 无数台虚拟电台"。**
任何人用一个客户端连上来，就成了一名坐在 shack 里的火腿：调频率、选模式、给功率、转天线，
然后听到的、发出的声音，全部由服务器上的物理模型算出来。

> 客户端是一台**电台**，服务器是**地球、大气层和所有其他电台**。

![VARadio M1 客户端](docs/images/m1-client.png)

---

## 状态：M1 完成（两台客户端可以通话）

| 里程碑 | 内容 | 状态 |
|---|---|---|
| M0 | 协议、握手、时钟、Web 客户端 | ✅ |
| **M1** | **SSB 全线音频、逐接收者混音、频谱与瀑布、S 表** | ✅ **完成** |
| M2 | HF 电离层：MUF / D 层吸收 / 昼夜 / QSB | ⬜ 下一步 |
| M3 | CW / FM / 中继 / 数字模式 / 频段计划 | ⬜ |
| M4 | rigctld + 虚拟声卡 → WSJT-X / fldigi | ⬜ |
| M5 | 分片、观测、压测、公测 | ⬜ |

### M1 里真正发生了什么

你在 7.030 MHz 按下发射，说一句话。这句话**没有被路由给任何人**。它变成：

```
麦克风 → 希尔伯特变换取解析信号 → 复包络 m(t)
                                        │
   对每一个收听者：  y(t) = Σ g·m(t)·e^{j2πδt} + 噪声
                                        │
                      IF 滤波 → 取实部 → AGC → 你的耳机
```

`δ` 是两个台站的频率差，`g` 由自由空间损耗、天线增益和距离算出。
**没有一个字节是"发到某个频道"的**——两个台站能听见彼此，是因为算术说他们落在同一个通带里；
偏 10 kHz 就听不见，是因为滤波器说听不见。

四个可测量的事实：

| 事实 | 怎么验证 |
|---|---|
| 同频能听到 | `two_clients_talk_over_ssb_and_ten_kilohertz_is_silence` |
| 偏 10 kHz 是静音 | 同一个测试的后半段 |
| 100 W 比 5 W 高约 13 dB | `a_hundred_watts_beats_five_watts_on_the_s_meter` |
| 通带内是谁，是算出来的 | `RX_MIX_INFO` 报出呼号、频偏、电平、SNR |

---

## 快速开始

> **用 release 构建。** debug 构建的 DSP 慢 12 倍（每 20 ms tick 要 9.6 ms 而不是 0.78 ms），
> tick 追不上就会丢帧，听起来像断续和爆音。`varadiod` 启动时会对 debug 构建打印警告。

```bash
cargo run --release -p varadiod -- --bind 127.0.0.1:8080
cd apps/web && pnpm install && pnpm run dev      # http://localhost:5173
```

打开两个浏览器标签页，各按一次"连接"，就能隔着一个上海听到成都。
页面加载即连上（接收不需要任何权限）；**点一下页面**打开音频，按住空格或"按住发射"说话。

或者构建后由服务端直接托管：

```bash
cd apps/web && pnpm run build
cargo run --release -p varadiod -- --static-dir apps/web/build   # http://127.0.0.1:8080
```

### 让手机也能用（局域网）

```bash
cargo run --release -p varadiod -- --bind 0.0.0.0:8080 \
    --static-dir apps/web/build --beacon-audio data/audio/q1asa.s16le
```

手机和电脑连同一个 WiFi，打开 `http://<电脑的局域网 IP>:8080` 即可**收听**。
第一次会有防火墙提示，或者用管理员 PowerShell 放行：

```powershell
New-NetFirewallRule -DisplayName 'VARadio (TCP 8080)' -Direction Inbound `
    -Protocol TCP -LocalPort 8080 -Action Allow -Profile Private
```

> **手机只能听，不能发。** iOS 和 Android 都要求 *安全上下文* 才允许 `getUserMedia`，
> 而 `http://192.168.x.x` 不算——只有 `https://` 和 `localhost` 算。
> 页面会明确说明这一点，不会给你一个含糊的权限错误。
> 要在手机上发射，需要一个证书（自签 + 在手机上信任根证书，或反向隧道）。

---

## 验证

```bash
cargo test --workspace      # 116 个测试
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cd apps/web && pnpm run check && pnpm run build
```

值得单独说的几个：

| 测试 | 它守的是什么 |
|---|---|
| `analytic_signal_keeps_only_positive_frequencies` | 上下边带不会互换。Hilbert 核是反对称的，反转一次就把 USB 变成 LSB —— 这个 bug 代码审查看不出来，只在这条测试里现形 |
| `a_far_off_frequency_station_is_rejected` | 偏 6.5 kHz 的信号必须被信道滤波器压到 −90 dB |
| `ten_kilohertz_away_is_silence` | 引擎层：同一台发射机、同一功率，只改频率就收不到 |
| `two_clients_talk_over_ssb_...` | 协议层：两个真实 WebSocket 客户端之间的完整链路 |
| `hello_wire_bytes_are_frozen` | 线上字节被冻结，改格式必须升主版本号 |
| `arbitrary_bytes_never_panic` | 随机字节喂解码器只返回错误，不 panic |

### 用真语音验，而不是用单音

单音测不出相位失真，也测不出电平规划错误——它只会告诉你"有个正弦波出来了"。

```bash
# 把一段录音推过完整的发射→传播→接收链路，导出听感文件
cargo run --release -p shard --example relay -- in.s16le out.s16le 1800 100 [off]
#                                                  距离 km ┘    ┘功率   ┘关掉 AGC
```

对 24 秒的中英文测试录音（Q1ASA CQ，1800 km，100 W）：

| 指标 | 值 | 含义 |
|---|---|---|
| 包络相关 | 0.992 | 语音起伏完整保留，这是可懂度的主指标 |
| 总谐波失真 | −68 dBc | 链路是线性的 |
| 静音段底噪 | −56 dBFS | 空波段是安静的嘶声，不是轰鸣 |
| 峰值 / 削波 | −9.6 dBFS / 0 | 有 AGC 的余量，不会破音 |

结果在 [docs/audio/](docs/audio/)：`q1asa-source.wav` 是原始录音，
`q1asa-relayed-1800km.wav` 就是浏览器里会听到的东西。

---

## 仓库结构

```
VARadio/
├── crates/
│   ├── varp/          协议参考实现：帧层、19 条消息、能力协商、金标准向量
│   ├── dsp/           Hilbert、SSB 调制解调、FIR/双二阶滤波、AGC、噪声
│   ├── prop/          自由空间损耗、天线增益、噪声底、S 表换算
│   ├── shard/         电台状态机与信号总线：逐接收者混音、频谱、表头
│   └── varadiod/      WSS 服务、会话状态机、50 Hz 仿真循环、静态托管
├── apps/web/          SvelteKit 客户端
│   └── src/lib/       varp/（手写 CBOR + 协议）· audio.ts（麦克风与抖动缓冲）
├── proto/varp.cddl    权威 schema
├── docs/              设计文档与路线图
└── tools/screenshot.mjs  CDP 截图（真实时钟）
```

---

## 设计文档

| 文档 | 内容 |
|---|---|
| [01 愿景与范围](docs/01-vision.md) | 定位、与 HamSphere / WebSDR / TCI 的差异、非目标 |
| [02 系统架构](docs/02-architecture.md) | 分片、数据流、延迟预算、容量与成本、选型理由 |
| [03 仿真模型](docs/03-simulation-model.md) | 传播公式、收发信机链、模式表、噪声模型、标定用例 |
| [04 VARP 协议规范](docs/04-varp-protocol.md) | 帧格式、消息目录、CDDL、一致性等级、完整会话示例 |
| [05 客户端与互通](docs/05-client-interop.md) | UI、音频踩坑清单、rigctld / 虚拟声卡链路 |
| [06 路线图与验收](docs/06-roadmap.md) | 里程碑、TC 测试表、风险登记册、成本 |

---

## 协议一览

```
 0      1      2      3      4      5      6      7
+------+------+------+------+------+------+------+------+
| 'V'  | ver  |  type (u16) | flags (u16) | stream (u16)|
+------+------+------+------+------+------+------+------+
|      seq (u32)      |        sim_time_us (u64)         |
+---------------------+-----------------------------------+
|    payload_len (u32)|           CBOR payload …          |
+---------------------+-----------------------------------+
```

- **一条连接，全部功能**：控制、音频 (`stream 1`)、频谱 (`stream 32`) 共用同一个帧层
- **传输无关**：WSS / TCP / UDP+FEC / QUIC
- **可演进**：不认识的类型默认丢弃，只有置了 `MUST_UNDERSTAND` 才致命
- **服务器权威**：每个 `RIG_SET` 都回一条"实际生效"的 `RIG_STATE`，包括被夹紧的原因

---

## 呼号与合规

默认使用 **`Q` 前缀虚拟呼号**（如 `Q2AAA`）。`Q` 段 ITU 未分配给任何国家，
因此虚拟操作员不可能被误认成真实火腿。用户如需使用真实呼号，走可选校验通道。

---

## 许可证

[Apache-2.0](LICENSE)
