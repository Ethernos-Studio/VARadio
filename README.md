# VARadio

**在云端运行的一台"虚拟地球 + 虚拟电离层 + 无数台虚拟电台"。**
任何人用一个客户端连上来，就成了一名坐在 shack 里的火腿：调频率、选模式、给功率、转天线，
然后听到的、发出的声音，全部由服务器上的物理模型算出来。

> 客户端是一台**电台**，服务器是**地球、大气层和所有其他电台**。

![VARadio M0 客户端](docs/images/m0-client.png)

---

## 状态：M0 完成（协议骨架）

| 里程碑 | 内容 | 状态 |
|---|---|---|
| **M0** | 协议、握手、时钟、Web 客户端 | ✅ **完成** |
| M1 | SSB 双向音频（两人能通） | ⬜ 下一步 |
| M2 | HF 传播与噪声标定 | ⬜ |
| M3 | CW / FM / 中继 / 数字模式 / 频段计划 | ⬜ |
| M4 | rigctld + 虚拟声卡 → WSJT-X / fldigi | ⬜ |
| M5 | 分片、观测、压测、公测 | ⬜ |

**M0 有的东西**

- 完整的 VARP v0.1 帧层（24 字节头、分批、序列号、抑制未知类型）
- 8 条会话消息：`HELLO` `WELCOME` `AUTH` `AUTH_RESULT` `BYE` `ERROR` `PING` `PONG`
- 握手的服务端状态机 + 客户端状态机，以及**能复现线上行为的端到端测试**
- 能力位图协商（服务端诚实地声明"什么都还没实现"）
- 三级错误模型：可恢复的 payload 错误不断连，分帧损坏立刻断
- 浏览器客户端：握手时间轴、能力协商表、RTT 与时钟偏移、实时帧日志

**M0 没有的东西**：没有音频，没有频谱，没有传播模型。那正是 M1 和 M2。

---

## 快速开始

### 1. 跑服务端

```bash
cargo run -p varadiod -- --bind 127.0.0.1:8080
# → ws://127.0.0.1:8080/ws   http://127.0.0.1:8080/healthz
```

### 2. 跑客户端

```bash
cd apps/web
pnpm install
pnpm run dev          # http://localhost:5173，Vite 会把 /ws 代理到 8080
```

或者先构建，让 `varadiod` 直接托管：

```bash
cd apps/web && pnpm run build
cargo run -p varadiod -- --static-dir apps/web/build
# → http://127.0.0.1:8080
```

### 3. 或者一条命令（需要 Docker）

```bash
docker compose -f deploy/compose.dev.yml up --build
# → http://127.0.0.1:8080
```

---

## 验证

```bash
cargo test --workspace      # 56 个测试：协议、金标准字节、握手、错误路径
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cd apps/web && pnpm run check && pnpm run build
```

其中有几个值得一提的：

| 测试 | 它守的是什么 |
|---|---|
| `hello_wire_bytes_are_frozen` | 线上字节被冻结，改格式必须升主版本号 |
| `arbitrary_bytes_never_panic` | 随机字节喂进解码器只会返回错误，不会 panic |
| `a_truncated_batch_is_fatal` | 分帧损坏立刻断连，避免流错位被当成正常 |
| `a_malformed_payload_is_recoverable` | 单条消息坏了但分帧还在，会话必须活下来 |
| `auth_before_hello_is_a_fatal_state_error` | 状态机顺序不可绕过 |

---

## 仓库结构

```
VARadio/
├── crates/
│   ├── varp/                 协议参考实现：帧层、消息、能力协商、金标准向量
│   └── varadiod/             服务器：WSS 握手、会话状态机、健康检查、静态托管
├── apps/web/                 SvelteKit 客户端 + TypeScript 版协议实现
│   └── src/lib/varp/         cbor.ts（200 行手写 CBOR）· codec.ts · client.ts
├── proto/varp.cddl           权威 schema
├── docs/                     设计文档与路线图
├── tools/screenshot.mjs      CDP 截图（真实时钟，不虚拟化）
└── deploy/                   Dockerfile 与 compose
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

- **一条连接，全部功能**：控制、音频、频谱、事件、时间共用同一个帧层
- **传输无关**：WSS / TCP / UDP+FEC / QUIC
- **可演进**：不认识的类型默认丢弃，只有置了 `MUST_UNDERSTAND` 才致命
- **可回放**：每帧带仿真时间戳，控制事件重放即逐采样复现

---

## 呼号与合规

默认使用 **`Q` 前缀虚拟呼号**（如 `Q2AAA`）。`Q` 段 ITU 未分配给任何国家，
因此虚拟操作员不可能被误认成真实火腿。用户如需使用真实呼号，走可选校验通道。

---

## 许可证

[Apache-2.0](LICENSE)
