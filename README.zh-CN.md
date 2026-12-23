# LogStream

[![CI](https://github.com/LiHtCocoa/logstream/actions/workflows/ci.yml/badge.svg)](https://github.com/LiHtCocoa/logstream/actions/workflows/ci.yml)

**基于 Rust + GPUI 0.3.0 的原生桌面流式日志采集器、实时彩虹高亮与 Zip+Zstd 归档工具。**

![LogStream 界面截图](docs/assets/screenshot.png)

LogStream 采用严格的三层架构：纯函数核心、带边界环形缓冲的数据面，以及虚拟化的 GPUI 视图层。

## 主要特性

- **实时流式预览**：默认保留 50,000 行预览窗口，分块环形缓冲与无锁快照。
- **实时彩虹高亮**：支持正则规则、固定色相、文本哈希、捕获组彩虹四种着色方式，视口高亮使用 256 项 LRU 缓存。
- **多日志源**：本地进程流、ADB logcat、HarmonyOS HDC hilog 与串口；高频模拟源（100 / 5k / 20k / 50k 行/秒及突发注入）通过可选的 `mock-device` feature 启用。
- **搜索与过滤**：正则/纯文本搜索与跳转、仅着色/仅匹配模式、密度小地图和行详情抽屉。
- **全量录制与预览切片**：流式 Zip + Zstd `.lsarc` 归档，原子落盘、秒级元数据列表、重命名/导出/删除、外部编辑器打开及 1 GiB LRU 临时缓存清理。
- **按需动画**：仅当可见行正在发光衰减或滑入时请求下一帧，空闲时保持低 CPU。
- **高吞吐内存安全**：环形更新合并、有界控制事件通道、可取消采集流；50k 行/秒压测下不会出现无界队列或线程泄漏。
- **确定性优雅退出**：关闭窗口、应用退出及 Unix `SIGINT`/`SIGTERM` 会汇合采集线程与后台 I/O 任务，完成活动录制落盘并清理临时缓存。

## 快速开始

### 环境要求

- Rust **1.100.1+**（已在 `rustc 1.100.1` 验证；GPUI 0.3.0 需要稳定的 `std::mem::DropGuard`）。
- Windows 需要 MSVC 构建工具；macOS 需要 Xcode 命令行工具；Linux 需要以下系统库：

`@bash
sudo apt-get install -y pkg-config libfontconfig1-dev libfreetype6-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libwayland-dev libvulkan-dev
`@

### 编译与运行

`@bash
cargo run --release -p logstream-app
`@

产物位于 `target/release/logstream.exe`（Windows）或 `target/release/logstream`（Linux/macOS）。

默认构建仅包含真实日志源。如需启用合成模拟源并在启动时自动选中，请启用可选 feature：

`@bash
cargo run --release -p logstream-app --features mock-device
`@

### 测试与检查

`@bash
cargo test --workspace
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
`@

测试覆盖 UTF-8 高亮与状态机属性测试、50 万行环形缓冲压测、10 万行 Zip+Zstd 压缩、归档原子性、50k 行/秒内存压测、优雅退出录制落盘及无头 GPUI 视图测试。

## 文档

- [使用指南](docs/USAGE.md)
- [架构说明](docs/ARCHITECTURE.md)
- [更新日志](CHANGELOG.md)
- [参与贡献](CONTRIBUTING.md)
- [English README](README.md)

## 数据与隐私

LogStream 完全在本地运行。日志、归档和配置仅保存在本机，除非你主动导出归档。不收集任何遥测数据。

## 许可证

[Apache License 2.0](LICENSE)
