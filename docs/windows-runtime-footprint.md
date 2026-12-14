# Windows 发布体积与资源检查

2026-12-14，Windows x64 MSVC，Rust 1.99.0。本文记录最小窗口、相同图标界面与
窗口生命周期三个场景。它们各自回答一个问题，数据不能直接套用到带网络服务、
托盘、业务逻辑或其他媒体依赖的完整应用。

## 应用构建选择

| 需求 | 选择 |
| --- | --- |
| 普通桌面应用 | `window` 在 Windows 上启用 `windows-win32`，默认使用 DirectWrite。默认配置保留剪贴板 |
| Windows 系统文字 | `windows-win32`，等价于 `windows-host,windows-directwrite` |
| 只使用 Rust 文字及 GDI 后备 | 关闭默认功能，选 `windows-host,windows-rust-text`。两个文字后端同时启用时，显式选择的 Rust 后端优先 |
| 固定单色图标 | 构建期用 `zsui-iconc` 或 `IconAsset::to_mask_pack` 生成多档蒙版，运行时选 `static-icons` |
| 动态几何或原色 SVG | `path-icons` 直接绘制类型化路径。`custom-icons` 额外支持运行时 SVG 解析 |
| 大量缩略图 | 使用 `ZsImageFrameCache` 或 `stable::ImageFrameCache`，按总解码字节和条目数淘汰，按需解码 |
| 常驻后台的窗口 | 对可由应用状态重建的界面显式启用 `release_view_when_hidden()`。后台用 `publish_if_changed` 过滤相同的显示快照 |

Cargo 功能按依赖图合并。用 `cargo tree -e normal` 检查实际应用。默认 Windows 构建不引入
`cosmic-text`、`skrifa`、`read-fonts` 或 `swash`。仅启用静态图标不会引入
`tiny-skia`、`resvg`、`usvg` 或 XML 解析器。其他依赖仍可能自行启用这些库。
[功能矩阵](../scripts/check-feature-matrix.ps1)包含依赖图断言及不同窗口、标题栏、编辑器和图标的编译组合。

## 最小窗口

使用[同一示例](../examples/ui_performance_minimal.rs)、相同工具链与锁文件，
release、`opt-level=z`、Thin LTO、一个代码生成单元、剥离符号、未签名。
ZIP 只含同名 EXE，使用 .NET Optimal 压缩。对照为[上一轮工作区测量](ai/maintenance-stage1.md#发布体积)。
两次构建之间还包含其他框架修改，单后端差异另用下一组对照观察。

| 构建 | 原 EXE 字节 | 新 EXE 字节 | 降幅 | 原单文件 ZIP 字节 | 新单文件 ZIP 字节 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 默认，含通用剪贴板 | 2,797,568 | 890,880 | 68.16% | 1,250,739 | 467,113 |
| 仅窗口、按钮和文字 | 2,795,008 | 888,320 | 68.22% | 1,249,147 | 466,155 |

默认 EXE 为 870 KiB，通用剪贴板在这个最小示例中增加 2,560 字节。
两个新构建均未引入 Rust 字体引擎。未测量包含外部资源的安装目录或安装器。

复测前后使用相同的 EXE 文件名。第二个构建关闭了通用剪贴板服务，窗口文字后端仍为
DirectWrite。单文件 ZIP、主程序和完整安装包属于不同指标。

```powershell
cargo build --release --locked --example ui_performance_minimal
cargo build --release --locked --example ui_performance_minimal --no-default-features --features window,button,label
```

## 图标与文字的独立对照

选取仓库内 9 个 MIT 授权的 Fluent System Icons，包括保存、文件、复制、搜索、设置、
添加、删除、用户和勾选。固定 660 × 256 的测试窗口、双语标题、编辑框、按钮和交互。
同一份测试代码分别链接两套文字和图标功能，其他功能为 `windows-host,window-chrome,button,label,textbox`。
每个图标预编译 24、30、36、42、48 像素五档。四个窗口均完成两次点击、两个输入字符和
三条应用消息。相同文字后端下，蒙版版与 SVG 版的 96 DPI 窗口截图逐字节一致。

| 文字后端 | 运行时 SVG 的 EXE 字节 | 预编译蒙版的 EXE 字节 | 单独更换图标方式的降幅 |
| --- | ---: | ---: | ---: |
| DirectWrite | 1,680,896 | 1,075,200 | 36.03% |
| 可选 Rust | 3,531,264 | 2,955,776 | 16.30% |

从可选 Rust 加运行时 SVG 改为 DirectWrite 加预编译蒙版，测试程序减少 2,456,064 字节
（69.55%）。这组对照保留了全部 9 个图标，未使用占位图。切换文字后端后文字像素会变，
截图一致性只在同一文字后端内比较。二进制包含全部五档蒙版，未包含编译器和调试符号。

蒙版保留透明度，运行时按主题着色。多色图标应继续使用原色 SVG 或位图。
参见[图标编译与加载](native-icons.md#precompiled-application-icons)。

当前可选 Rust 组合中，`cosmic-text 0.19` 使用 `skrifa 0.40`，
`swash 0.2.10` 和 ZSUI 使用 `skrifa 0.44`。两代依赖只影响显式选择该后端的构建。
跨版本替换需要上游接口兼容和字体回归证据，本轮保留锁定版本。

## 窗口与内存

在独立 Win32 测试桌面上，使用 320 × 120 的中英文标签和编辑框。每个进程预热 20 轮，
测量 100 次窗口创建关闭和 200 次隐藏恢复。每 20 轮关闭后采 20 个私有内存样本，
间隔 100 ms，取中位数。比较第一和最后一个暖态检查点，沿用
[`max(3%, 512 KiB)` 门槛](memory-stability-plan.md#验收指标)。保留同一绘制会话，
在关闭后的第 4 秒和会话结束后复查 GUI 资源，不主动裁剪工作集。

| 进程 | 暖态私有内存 KiB | 最终私有内存 KiB | 增量 KiB | 峰值工作集 KiB |
| --- | ---: | ---: | ---: | ---: |
| 1 | 2,488 | 2,832 | +344 | 14,444 |
| 2 | 2,556 | 2,824 | +268 | 14,500 |
| 3 | 2,508 | 2,840 | +332 | 14,520 |
| 4 | 2,520 | 2,852 | +332 | 14,496 |
| 5 | 2,560 | 2,852 | +292 | 14,492 |

五个独立进程均通过 512 KiB 门槛。每个进程首尾均为 12 个 GDI 对象、5 个 USER
对象和 166 个内核句柄。每批测试线程 Rust 分配的正向净留存为 0。测试程序 SHA-256
前缀为 `5439A31D57949BAC`。此处验证固定负载下的回收，未做跨后端配对内存排名，
也未覆盖多窗口、长列表或持续图像切换。

用下面的命令单独复核一次。退出码验证对象释放，`within_budget` 单独记录私有内存是否超限。

```powershell
cargo test --release --locked --no-default-features --features windows-win32,native-host,button,label,textbox,native-smoke --lib win32_frame_lifecycle_releases_windows_and_hidden_plans -- --ignored --nocapture --test-threads=1
```

释放策略只保存有稳定 ID、类型仍兼容的普通编辑位置和非受控滚动偏移。密码、预编辑、
撤销历史和旧绘制树不随恢复带回。应用负责持久状态及外部资源。已有图片可继续通过
`Arc` 使用已淘汰的像素，缓存上限不等于进程内存上限。

## 验证范围

Windows 实测覆盖原生窗口、隔离剪贴板、UIA 文本范围、普通及透明窗口重绘。
DirectWrite 常规文字中间位图上限为 128 KiB，每个文本框按完整范围排版，
在 100%、125%、150%、200% 缩放下比较分块与整幅渲染的折行、省略号和中英文混排。
桌面仍一次呈现完整更新。macOS ARM64 和 Linux x64 的 Direct、GTK、Lite 已按目标
交叉检查，未对这些系统的窗口体验或内存作实机结论。

锁定的 129 组功能编译检查和 6 组依赖图断言均通过。默认、关闭默认、全功能的库测试
分别通过 451、289、1,025 项。可选 Rust 宿主单独通过 545 项。常规测试默认跳过的
桌面场景按需要独立运行。66 组文字对照里，Rust 候选的几何通过 61 组，
字体和字形各匹配 62 组，已知的 5 组表情和混排差异仍保留。
