# 阶段 1 验证记录

2026-12-14，基于 `7c979bc` 的工作区。Windows x64 的目标系统版本为
`10.0.26300`，工具链为 Rust 1.99.0 MSVC，使用仓库锁定的依赖。
本记录对应[任务清单](maintenance-queue.md)中的 M01–M04。专项只列本次涉及的场景。

## 输入框与剪贴板

- 520 × 360 DP 窗口左右各留 20 DP，默认输入框宽 480 DP。按 520 → 156 → 520 DP
  改变窗口宽度，在 96、120、144、192 DPI 下检查提示、长中文、组合字符、表情、
  行内按钮及水平滚动。显式宽度、宽度上限和紧凑对齐仍然生效。
- 96 DPI 下，默认光标和文字起点统一为 x=30。内边距占满内容区时隐藏光标，
  保留原值。程序主动聚焦和全选各只合成一份编辑装饰。重绘保留中文预编辑和光标锚点。
- 备注框原先在裁剪后丢失右边和下边。GDI+ 像素测试覆盖 1–4 像素描边，
  比较裁剪前后的完整图像。Direct2D 透明表面测试检查四边颜色和外侧透明度。
  [共用几何](../../src/render_protocol.rs)保留半像素内缩，极小尺寸不会生成负宽度路径。
- 默认配置加编辑控件、关闭默认功能的精简编辑构建和全功能构建均使用独立窗口站验证。
  选中、复制、剪切、替换粘贴、一次撤销、无效内容保护、中文预编辑与提交，
  以及密码框禁止复制与剪切，均由测试断言。未读取或写入用户剪贴板。
- [通用交互示例](../../examples/native_smoke_run.rs)改用控件 ID。原固定坐标在当前布局下
  没有送达任何输入字符。修正后 Win32 收到 4 个输入字符、1 次文本拖动、2 次列表选择、
  1 次勾选和 2 次保存，执行 9 条命令，未处理点击与按键均为 0。单独点击空白区域的
  反例能报告 1 次未处理点击。冒烟材料齐全与操作送达分别检查。

相关测试见[输入与定位](../../src/native_editor_tests.rs)、[剪贴板与撤销](../../src/native_text_edit.rs)、
[隔离剪贴板](../../src/platform/windows/tests.rs)、[普通窗口像素](../../src/windows_offscreen.rs)
和[透明表面像素](../../src/platform/windows/direct2d.rs)。

## 按帧重绘与资源所有权

普通和透明窗口各自收到 1,000 次请求，绘制前没有提前重建，下一次绘制各重建一次，
最终显示 1,000。普通窗口隐藏期间仍按顺序接收两条命令，恢复后显示“中文12”。
重建或恢复中发布的更新留给下一帧。空闲时没有遗留绘制或重建消息。
透明窗口的连续绘制计划只呈现最后一个，首帧仍在显示前准备。
计数以宿主绘制回调为准，不代表显示器垂直同步。

拖动中收到命令或重绘不会被计为松开。挂起后清除捕获，恢复后的首次移动不会结算旧拖动。
启用 `release_view_when_hidden()` 后，隐藏窗口释放绘制计划、文字测量表和透明表面。
普通启动与冒烟启动均在事件循环尚未退出时用弱引用检查首帧，验证旧场景已经释放。
应用显式管理的低层 `NativeWindowHost` 保留可查询的启动记录。

相关测试见[绘制与恢复](../../src/platform/windows/integration_tests.rs)、
[资源生命周期](../../src/platform/windows/frame_lifecycle_tests.rs)和[宿主交接](../../src/platform/desktop_runtime/mod.rs)。

## 条目备注

[文档编译](../../src/ui_document_runtime.rs)覆盖 1 MiB 线程栈上的 16 层嵌套。
[布局与状态](../../src/native_recipe_tests.rs)覆盖嵌入文档解码、点击区域、可访问名称、
列表选中、键盘定位和四档缩放。连续反转 40 次，每次只调用一次当前回调，旧回调均释放，
命中目标数量和相同顺序下的绘制指令数量稳定。

[窗口交互](../../examples/entry_notes.rs)通过稳定 ID 依次编辑两条备注、反转列表、
滚动并用方向键切换。记录 5 次点击、1 次滚动、2 次键盘选择、1 次输入法提交、
共 11 条应用消息，未处理点击和滚动均为 0。最终 `minutes` 对应“核对日期”，
`plan` 对应“周五完成”。未找到目标的脚本操作会返回带控件 ID 的错误。

## 专项证据边界

### 多平台

| 目标 | 本次证据 | 仍需补验 |
| --- | --- | --- |
| Windows x64 Win32 | 原生窗口、离屏像素、独立剪贴板、UIA 文本值与范围 | 真实输入法候选窗、跨物理显示器移动 |
| macOS ARM64 AppKit | `aarch64-apple-darwin` 库与交互示例交叉检查 | 本机窗口、Command 快捷键、预编辑与隐藏恢复 |
| Linux x64 Direct | `x86_64-unknown-linux-gnu` 库与交互示例交叉检查 | X11、Wayland 分开验证窗口和剪贴板 |
| Linux x64 GTK4、Lite | 分配置交叉检查库与交互示例 | 各自窗口、缩放、回退字体与隐藏恢复 |

### 内存与原生资源

在独立 Win32 桌面用 release 测试程序运行。每个进程先预热 20 轮，再创建和关闭
100 次窗口，每次隐藏和恢复两次。每 20 轮核对一次关闭后的状态。每个检查点采集
20 次 Private Bytes，间隔 100 ms，取中位数。最终增量按末次减首个暖态检查点计算。
沿用[回收门槛](../memory-stability-plan.md#验收指标) `max(3%, 512 KiB)`，本场景为 512 KiB。

接入窗口启动数据所有权修复后的五个独立进程，增量为 +700、−488、−124、+816、
+896 KiB，其中三组超过门槛。补入点击统计后的五组为 +640、+124、+888、+744、
+636 KiB，其中四组超限。这两批未做交替配对，不能将差值归因于某项改动。

后一次复测的第 4 组在关闭后约 2 秒记录到 GDI 从 12 增至 14、USER 从 5 增至 6。
独立对照中，关闭绘制会话时两次均立即降回 12 和 5。保留同一会话并持续处理消息时，
两次均在约 1.8 秒后降回 12 和 5。为区分空闲缓存与持续增长，保留即时和 2 秒计数，
在同一绘制会话的第 4 秒比较暖态和末尾计数，结束会话后再次检查。私有内存仍取原
20 次样本，不主动清空缓存或裁剪工作集。

最终复测使用同一测试二进制的五个独立进程，SHA-256 前缀为 `1845667511B2429D`。
30 个检查点中，18 个在 2 秒时仍有上述三个对象。到第 4 秒，30 次均为 12 个 GDI、
5 个 USER 和 154 个内核句柄。五次结束绘制会话后 GDI、USER 计数均为 12、5。
全部主窗口、辅助窗口和旧绘制计划的释放断言通过。

| 进程 | 暖态私有内存 KiB | 最终私有内存 KiB | 增量 KiB | 最终工作集 KiB | 峰值工作集 KiB | 私有内存门槛 |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 3,488 | 3,228 | −260 | 13,756 | 16,384 | 通过 |
| 2 | 3,404 | 3,988 | +584 | 14,116 | 16,332 | 超限 |
| 3 | 3,284 | 3,552 | +268 | 13,848 | 16,304 | 通过 |
| 4 | 3,120 | 3,964 | +844 | 14,412 | 16,304 | 超限 |
| 5 | 3,416 | 3,292 | −124 | 13,784 | 16,408 | 通过 |

**私有内存回收门槛未通过。** 25 个测量批次中，测试线程 Rust 分配的正向净留存均为 0。
两个超限进程的默认堆已分配量均减少 3,144 字节，已提交容量分别增加 396 和 264 KiB，
只能解释部分变化。该统计不涵盖所有原生堆、线程和系统缓存，尚不能确认或排除泄漏。
M10 需在同一负载下补充分配来源和跨进程配对证据。单进程测试的退出码只表示对象
生命周期断言结果，另看 `within_budget` 判断私有内存。

### 发布体积

同一 [Minimal 应用](../../examples/ui_performance_minimal.rs)，Windows x64，release、
`opt-level=z`、Thin LTO、单代码生成单元、移除符号，未签名。功能差异仅为默认开启的
`clipboard`。压缩包只含同名 EXE，使用 .NET ZIP 的 Optimal 压缩。

| 构建 | EXE 字节 | 单文件 ZIP 字节 |
| --- | ---: | ---: |
| `--no-default-features --features window,button,label` | 2,795,008 | 1,249,147 |
| 默认 | 2,797,568 | 1,250,739 |
| 增量 | 2,560（0.092%） | 1,592（0.127%） |

默认构建引入了 `arboard` 等依赖。这一示例没有主动调用图像剪贴板。
未测量完整安装目录、安装器及其他应用档位，不能据此预计富剪贴板应用的体积。

### 文字渲染

[文字对照](../text-rendering.md#acceptance-order)共 66 组，几何通过 61 组，
字体与字形各完全匹配 62 组，微软雅黑中文 6 组均通过。与历史结果一致。
两组半粗体表情和两组半粗体混排存在回退字体差异，一组粗体表情存在位置差异。
保留差异图和结构化结果，未将几何通过计作像素等效。

另一项独立实验分别只链接 `windows-directwrite` 或 `windows-rust-text`，
在 1,000 × 700 的内存位图上绘制相同的四行中英文。每个进程先绘制 12 帧，
预热 3 秒后采集 20 次。10 对独立进程交替启动，表中内存为各进程中位数的中位数。

| 后端 | EXE | 单文件 ZIP | 私有内存 | 工作集 |
| --- | ---: | ---: | ---: | ---: |
| DirectWrite | 154 KiB | 83,326 字节 | 4.32 MiB | 12.02 MiB |
| HarfRust / Swash | 2,064 KiB | 891,273 字节 | 6.47 MiB | 13.05 MiB |

Rust 路径减去 DirectWrite 的配对私有内存差值中位数为 2,192 KiB，
95% 自助法区间为 2,168–2,208 KiB。实验不含完整宿主、编辑、输入法和安装器。
两种路径的实际绘制结果也有差异。此结果仅用于评估后端。阶段 1 测量时
`windows-win32` 仍启用 `windows-rust-text`。后续版本已[改为默认使用 DirectWrite](../text-rendering.md#windows-paths)。同时启用两种后端时，
[Win32 测量和绘制](../../src/windows_gdi_renderer.rs)仍优先尝试 Rust，
因此单独增加 `windows-directwrite` 不能复现上述单后端对照。

## 复核入口

库测试通过数为无默认功能 287、默认 475、全功能 1,046。全功能库另有 9 项显式忽略，
需要专门环境的测试按场景单独运行。锁定依赖的 121 组功能检查、原生依赖边界和格式检查通过。
窗口重绘组 9 项通过，正常启动与冒烟启动均核对了首帧所有权。
Windows 基础窗口和交互窗口各有 6 项必需材料通过审查。
UIA 通过 `ValuePattern` 和 `TextPattern` 核实文本、选区、范围移动及屏幕矩形。

在仓库根目录使用 PowerShell。将 `ZSUI_LAYOUT_PROOF_DIR` 指向本次独立验证的绝对目录。
带 `--ignored` 或 `--include-ignored` 的指定测试需要 Windows 桌面。

```powershell
cargo test --locked --features full --lib -- editor_geometry_ editor_requested_focus editor_shortcuts_decorate rounded_editor_borders native_recipe_tests nested_document_compiles
cargo test --locked --features full --lib frame_rebuild -- --include-ignored --test-threads=1
cargo test --locked --features full --lib win32_smoke_counts_a_missed_click -- --ignored --test-threads=1
cargo run --locked --features full --example native_smoke_run -- windows $env:ZSUI_LAYOUT_PROOF_DIR --view
cargo run --locked --features full --example native_smoke_review -- windows $env:ZSUI_LAYOUT_PROOF_DIR
cargo test --locked --features full --lib editor_shortcuts_round_trip_on_an_isolated_clipboard -- --ignored --test-threads=1
cargo test --locked --features textbox,password-box,native-smoke --lib editor_shortcuts_round_trip_on_an_isolated_clipboard -- --ignored --test-threads=1
cargo test --locked --no-default-features --features windows-win32,textbox,password-box,native-smoke --lib editor_shortcuts_round_trip_on_an_isolated_clipboard -- --ignored --test-threads=1
cargo run --locked --features full --example entry_notes -- --verify
cargo test --locked --features full --example entry_notes entry_notes_native_reorder_scroll_and_edit -- --ignored --test-threads=1
cargo test --release --locked --no-default-features --features windows-win32,native-host,button,label,textbox,native-smoke --lib win32_frame_lifecycle_releases_windows_and_hidden_plans -- --ignored --nocapture --test-threads=1
.\scripts\check-windows-text-accessibility.ps1 -Locked
```
