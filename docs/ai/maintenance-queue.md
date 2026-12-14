# ZSUI 持续维护任务清单

执行前读取[维护规则](maintenance.md)。以下是候选验收范围，用户可随时调整先后顺序。通过一项后继续同一阶段，达到授权范围终点即停。

每轮按[四项检查](maintenance.md#贯穿各阶段的四项检查)判断是否涉及内存 M10、多平台 M08、文件大小 M11、文字渲染 M12。涉及哪项就随当前任务核验哪项，复用结果。专项也可单独点名执行，结束后回到原断点。

## 当前断点

本表是续接工作的入口。切换条目、暂停或完成阶段时同步更新。任务编号表示计划顺序，用户最新指令优先。

| 项目 | 内容 |
| --- | --- |
| 模式状态 | 阶段完成 |
| 当前阶段 | 1　稳住日常操作，M01–M04 功能验收通过 |
| 已授权的维护范围 | 2026-12-14 启动阶段 1，限 M01–M04 及相关检查 |
| 正在处理 | 无。阶段 1 的 Rust 后端内存结果保留。后续已[复测默认 DirectWrite 版本](../windows-runtime-footprint.md)，M08、M10 和 M12 的其他场景仍需单独验证 |
| 下一步 | 再次明确继续维护时进入阶段 2，从 M05 开始。也可以单独指定 M10 复核其他内存场景 |
| 需要用户决定 | 无 |
| 定时与后台执行 | 未设置 |

## 阶段 1　稳住日常操作

目标是让已反馈的问题成为可重复检查的场景。优先复用现有测试，补足遗漏的组合。以下项目代表待核验的结果，不预设旧问题仍然存在。

| 编号 | 状态 | 场景与通过条件 | 技术入口 |
| --- | --- | --- | --- |
| M01 | 通过 | 复核输入框自动宽度。520 × 360 DP 窗口左右各留 20 DP 时，默认列内输入框应宽 480 DP。检查空值、提示、长中文、表情、窄窗口和恢复宽度。显式宽度、上限和紧凑对齐应生效，行内按钮不被挤出，点击与光标位置匹配 | `view-widgets` · [原示例](../../examples/rust_first_view.rs) · [布局](../../src/view/layout.rs) |
| M02 | 通过 | 核对默认 `clipboard` 和关闭默认功能的编辑构建。在隔离剪贴板中检查选中、复制、剪切、替换粘贴和一次撤销。分别检查单行和多行粘贴、中文输入法提交、密码框禁止复制与剪切。无有效文本时原内容不得丢失 | `desktop-hosts` · [编辑行为](../../src/native_text_edit.rs) · [Win32 测试](../../src/platform/windows/tests.rs) |
| M03 | 通过 | 同一绘制回调前发出 1,000 次重建请求，核对一次重建与最终值。再组合悬停、输入、隐藏恢复和第二个窗口。重建中到达的新值保留到下一帧，命令与文本事件不丢失，静止后无多余重绘。对普通和透明窗口各取证 | `windows-renderer` · [帧调度](../appearance-and-runtime.md#frame-scheduling) · [窗口验证](../../src/platform/windows/integration_tests.rs) |
| M04 | 通过 | 运行条目备注场景。检查嵌套布局在正常调试栈上能打开，选择、输入、重排、滚动后备注仍归属原 ID。验证文档编译、布局和交互，区分各步骤的证据 | `ui-document` · [条目备注](../../examples/entry_notes.rs) · [文档运行时](../../src/ui_document_runtime.rs) |

**关联检查**　M01、M02 对照不同缩放下的文字、输入法和平台快捷键。M02 如改动默认功能，比较剪贴板依赖带来的体积变化。M03、M04 关注反复恢复窗口和重建界面后的内存与资源回收。

**阶段出口**　M01–M04 均有可复查结论。Windows 上的可见问题要有对应窗口或几何证据，交互要有事件与状态证据。对其他系统未验证的行为单列，不能据此宣告跨平台完成。

## 阶段 2　让 AI 组合外观，框架保证行为

| 编号 | 状态 | 场景与通过条件 | 技术入口 |
| --- | --- | --- | --- |
| M05 | 待核对 | 用标准按钮和自由布局的整张卡片表达同一操作。点击图标、标题或副标题，按 Enter、Space 或通过辅助技术激活，每次都只触发一次。禁用和取消不触发，不能出现第二个装饰焦点 | `app-authoring` · [稳定接口](../../src/stable.rs) · [保存卡片](../../examples/save_card.rs) |
| M06 | 待核对 | 对同一份表单和列表做两种视觉方案。改变外框、密度、字体和行内容，复用消息与更新逻辑。输入、选区、列表 ID 和键盘焦点保持一致。缺失能力先在[能力表](design-capabilities.md)中说明具体限制 | `view-widgets` · [外观和运行时](../appearance-and-runtime.md) |
| M07 | 待核对 | 复核[AI 编写界面验收题](authoring-acceptance.md)。用最小功能集完成表单、绘制和长列表，保留原断言并记录首编结果与修复次数。区分缺少 API、文档误导与实现错误 | `app-authoring` · [验收测试](../../tests/authoring_contracts.rs) |

**关联检查**　两种外观使用相同业务数据与操作。核对字体回退和文字几何，比较反复切换后的内存。新增资源或依赖时，检查精简构建能否排除未使用的能力。

**阶段出口**　三个场景通过，文档中推荐的接口均可编译。新增能力有明确使用场景和回归用例。主观视觉选择保留对比，等用户确认。

## 阶段 3　逐类核对控件

按[控件目录](../../src/component_catalog.rs)的 `component_name` 分组。初始清单覆盖 47 类。目录中的 `FirstPass` 表示已有首版实现，不能直接作为验收通过的依据。目录变化时先核对增删与改名。

| 编号 | 状态 | 目录标识 | 重点检查 |
| --- | --- | --- | --- |
| G01 | 待核对 | `text`、`textbox`、`password_box`、`number_box`、`auto_suggest` | 文字测量、输入、提示、校验、敏感数据与选区 |
| G02 | 待核对 | `button`、`toggle_button`、`checkbox`、`toggle`、`radio_button`、`slider` | 自定义内容、按下取消、键盘、选中与禁用 |
| G03 | 待核对 | `stack`、`grid`、`border`、`scroll`、`split_view`、`canvas` | 约束、裁剪、滚动、拖动、缩放与命中一致 |
| G04 | 待核对 | `list`、`grid_view`、`tree`、`table`、`items_repeater` | 稳定 ID、键盘定位、重排、虚拟化与滚动恢复 |
| G05 | 待核对 | `combo_box`、`date_picker`、`time_picker`、`color_picker` | 受控值、边界输入、弹层位置、确认与取消 |
| G06 | 待核对 | `navigation`、`tabs`、`breadcrumb`、`command_bar`、`accordion`、`settings_card` | 内容组合、窄屏、焦点顺序、选中及展开状态 |
| G07 | 待核对 | `content_dialog`、`flyout`、`menu_flyout`、`context_menu`、`teaching_tip`、`command_palette` | 焦点范围、嵌套、遮挡、关闭与焦点归还 |
| G08 | 待核对 | `badge`、`progress_bar`、`progress_ring`、`toast`、`info_bar`、`tooltip` | 状态表达、超时、动态更新与辅助技术公告 |
| G09 | 待核对 | `image`、`video`、`icon` | 比例、更新、内存释放、资源缺失与高对比度 |

每轮核对一个控件或一个共享缺陷。先查目录列出的缺口是否仍存在，再按四项检查补证据。例如 G01 检查字形与光标，G04 检查长列表反复滚动后的内存，G07 检查不同宿主的焦点归还，G09 检查解码缓存和随包资源。共享测试注明覆盖了哪些控件，避免逐项重复构建。每个控件保留独立结论，组内任一项未通过时不能整组勾选。

**阶段出口**　目录中的每项都有逐项结论和证据，未解决问题有明确去向。报告分别列出已核对、通过、受阻和待用户验收的数量。平台证明单列，不能以“已核对”代替“全部升级完成”。

## 阶段 4　多平台、性能、内存、文件大小与文字渲染

| 编号 | 状态 | 场景与通过条件 | 技术入口 |
| --- | --- | --- | --- |
| M08 | 待核对 | **多平台**。在各目标运行同一表单编辑、列表重排和按钮激活场景。核对最终窗口截图、布局、消息次数与载荷、焦点、输入法及无障碍树。平台允许的差异逐项说明，未实测的组合单列 | `desktop-hosts` · [原生验证](../native-host-smoke.md) · [平台证据](../v0.3-native-proof-ci.md) |
| M09 | 待核对 | **响应性能**。按固定负载比较冷暖启动、首帧、输入到显示、连续更新、滚动与恢复耗时，报告 p95 和空闲 CPU。对照 M10 与 M11，确认优化未转移成本或引入持续轮询 | `performance` · [性能矩阵](../ui-performance-matrix.md) |
| M10 | 待核对 | **内存**。对照单窗口和三窗口，覆盖文字密集页、表单、长列表与图片切换。按现有计划复测预热后 100 次创建／关闭和 200 次隐藏／恢复。检查静置后增长、峰值、缓存、线程及句柄，核对资源回收和退化门槛 | `performance` · [内存与稳定性计划](../memory-stability-plan.md) · [资源归属](../memory-ownership.md) |
| M11 | 待核对 | **文件大小**。按相同目标和发布参数比较主程序、运行目录、安装包或压缩包。定位增长来自依赖、代码、字体、图标还是其他资源。验证精简配置和正式应用没有意外携带 Viewer、测试或渲染对照工具，新增成本有可复查的用途 | `features` · [构建配置](../../Cargo.toml) · [分发产物](../../.github/workflows/release.yml) |
| M12 | 待核对 | **文字渲染**。覆盖中英文混排、标点、数字、粗体、彩色表情、连字和双向文字。检查换行、省略、基线、字形边缘与编辑位置。保留差异图和结构化结果，区分已知差异与新增回归 | `windows-renderer` · [多字体对照](../text-rendering.md#multi-font-proof-matrix) · [文字示例](../../examples/text_geometry_proof.rs) |

### 专项复核方法

- **M08 按目标分行。** Windows Win32、macOS AppKit、Linux Direct 的 X11 和 Wayland 分列。涉及 GTK4 或轻量后端时另列。标明系统版本、架构、后端、缩放和实际运行环境。x64 与 ARM64 证据分别保留，交叉编译不能代替[原生 ARM64 验证](../../.github/workflows/arm64-native-proof.yml)。涉及 Android 时按 `mobile-hosts` 区分接口契约与真实 Activity 运行。缺设备时保留补验条件。
- **M09、M10 用同一负载比较。** 固定内容、字体和窗口，区分首次与暖态。记录进程树及采样时点。Windows 分列 Private Bytes、工作集和峰值，Linux 分列 Private RSS、PSS、RSS，macOS 分列 physical footprint 和 RSS。只在相同口径下比较。正式内存结论按[对照测试方法](../memory-stability-plan.md#对照测试方法)报告配对差值与置信区间，资源回收按[验收指标](../memory-stability-plan.md#验收指标)判断。一次低点不能证明优化有效。
- **M11 保留可比构建。** 固定目标架构、工具链与 release 参数，锁定各版本依赖，注明签名、压缩和符号处理。保留 Minimal、Common、Full Native App、Viewer 四档。另用同一 [Minimal 示例](../../examples/ui_performance_minimal.rs) 对照默认构建与 `--no-default-features --features window,button,label`。核对功能差异，只有唯一变量是 `clipboard` 时才将差值归因于它。主程序已计入运行目录，三种大小分别报告，不相加。涉及框架发布时另记源码包 `.crate` 的大小和文件清单。
- **M12 分开看几何和像素。** Windows 使用 `text_geometry_proof` 对照 DirectWrite，覆盖 100%、125%、150%、200% 缩放。核对实际字体与字形、换行、基线和关键区域像素，保留 `summary.json` 与失败样本。该工具使用固定 RGB 子像素配置，系统 ClearType 和灰度效果另在隔离环境复核。macOS 与 Linux 按 `desktop-hosts` 使用各自系统字体与目标截图。光标和选区另做交互复核，检查中文预编辑、候选窗锚点和水平滚动后的点击位置。

**阶段出口**　M08–M12 在本次授权范围内均有结论和证据。新增退化已修复或由用户明确接受取舍。所需平台或基线缺失时保留待验证状态，不能将该专项标为通过。没有新问题时不自行扩充任务。

## 结果记录

[阶段 1 验证记录](maintenance-stage1.md)列出复核命令、实测范围和未通过的专项指标。

启动后按任务或控件追加一行。状态使用“待核对、进行中、待验证、待用户验收、受阻、通过、重开”。无适用场景时写明理由。重开时保留先前证据和新反例。

| 编号或控件 | 状态 | 条件与实际结果 | 测试名或证据位置 | 版本与平台 | 下一步或解除条件 |
| --- | --- | --- | --- | --- | --- |
| M01 | 通过 | 520 DP 窗口内框宽 480 DP。四档缩放下验证收窄与恢复、中文和组合表情点击、提示、实际行内按钮、零内容宽度。原窗口 9 条消息，未处理点击为 0 | [编辑回归](../../src/native_editor_tests.rs) · `automatic_editor_width_follows_the_cell_and_respects_explicit_constraints` · `rust_first_view --smoke` | 2026-12-14 · Windows x64 | macOS、Linux 窗口体验留 M08 |
| M02 | 通过 | 默认启用 `clipboard`。单行过滤控制字符，多行归一换行并保留制表符。复制、剪切、选区替换、一次撤销、空内容保护、中文预编辑与提交、密码保护通过 | [隔离剪贴板](../../src/platform/windows/tests.rs) · `editor_shortcuts_round_trip_on_an_isolated_clipboard` · [编辑测试](../../src/native_text_edit.rs) | 2026-12-14 · Windows x64 默认加编辑控件、精简和全功能构建 | 实际中文候选窗与非 Windows 窗口另验 |
| M03 | 通过 | 普通与透明窗口各合并 1,000 次请求，分别只重建一次，显示最终值。绘制和恢复期间的新请求进入下一帧，隐藏时命令按序执行，恢复后显示“中文12”。静止后没有残留绘制请求 | [窗口验证](../../src/platform/windows/integration_tests.rs) · [生命周期](../../src/platform/windows/frame_lifecycle_tests.rs) · `frame_rebuild` | 2026-12-14 · Windows x64 | 帧以宿主绘制回调计。进程私有内存预算单列于 M10 |
| M04 | 通过 | 1 MiB 栈编译 16 层嵌套。40 次反转均释放旧回调。原生窗口 5 次点击、1 次滚动、2 次键盘选择、1 次输入法提交，11 条消息，重排后两条中文备注仍对应原 ID | [文档交互](../../src/native_recipe_tests.rs) · `entry_notes_native_reorder_scroll_and_edit` | 2026-12-14 · Windows x64 调试构建 | 非 Windows 目标窗口留 M08 |

### 专项对照记录

按任务和专项关联，例如 `M01 / M12`。每个目标、场景和指标单独一行。数值附单位，差值取候选减基线，基线为零时只报绝对差。平台和文字差异可填预期行为、实际行为、失败用例及截图位置。没有数据时注明原因。

| 任务 / 专项 | 系统、架构与后端 | 场景、配置与指标 | 基线版本与结果 | 候选版本与结果 | 差异与判定 | 证据或补验条件 |
| --- | --- | --- | --- | --- | --- | --- |
| M01 / M12 | Windows x64 · Win32 | 96 DPI 默认输入框起点、极窄内容区 | 修改前光标 x=28、文字 x=30，零宽时触发越界断言 | 共用绘制矩形，光标 x=30。零宽时隐藏光标，保留输入值 | 100%、125%、150%、200% 的定位与滚动回归通过 | `editor_geometry_` 三例及原示例截图 |
| M02 / M12 | Windows x64 · 共享编辑 | 全选后选区与光标绘制 | 重复合成，共 8 条指令 | 只合成一次，共 5 条，结果与直接绘制一致 | 通过。复制和全选也不再为撤销记录额外复制整份文本 | `editor_shortcuts_decorate_the_selected_text_only_once` |
| M01 / M12 | Windows x64 · 离屏对照 | DirectWrite 与 Rust，66 组 | [历史记录](../text-rendering.md#acceptance-order)几何通过 61 组 | 本轮几何通过 61 组，字体与字形各匹配 62 组 | 4 组回退字体差异、1 组粗体表情位置差异仍在，未宣称等效 | `text_geometry_proof` 的 `summary.json` |
| M01、M04 / M08 | Windows x64 · GDI+、Direct2D | 备注框裁剪与外侧透明度 | 原右边和下边被裁掉，透明窗口外侧像素 alpha 为 128 | 1–4 px 描边裁剪前后像素相同，透明窗口四边外侧 alpha 为 0 | 复查原生和离屏截图，四边均完整 | `rounded_editor_borders` · [四档缩放](../../src/native_recipe_tests.rs) |
| M02 / M11 | Windows x64 · Minimal | 同一示例，仅切换 `clipboard` | 精简 EXE 2,795,008 字节，ZIP 1,249,147 字节 | 默认 EXE 2,797,568 字节，ZIP 1,250,739 字节 | EXE 增加 2,560 字节，ZIP 增加 1,592 字节 | [发布体积](maintenance-stage1.md#发布体积)，其他档位、完整安装目录留 M11 |
| M03 / M10 | Windows x64 · 正常与冒烟启动 | 选择隐藏释放策略，事件循环内检查首帧强引用 | 普通启动隐藏后仍有 3 份强引用 | 两条启动路径均降为 0，透明窗口隐藏后释放绘制表面 | 对象生命周期通过。进程内存另计 | `win32_frame_rebuild_releases_the_startup_snapshot_in_both_loops` |
| M03 / M10 | Windows x64 · 5 个独立 release 进程 | 各预热 20 轮、创建关闭 100 次、隐藏恢复 200 次 | 每进程首个暖态检查点，增量上限 512 KiB | −260、+584、+268、+844、−124 KiB。第 4 秒的 30 次资源计数均为 GDI 12、USER 5、内核句柄 154 | **私有内存 2/5 超限，专项未通过**。已确认绘制缓存释放，未确定其余占用来源 | [样本与原生资源](maintenance-stage1.md#内存与原生资源) · M10 补充分配归属和配对复测 |
| M01–M04 / M08 | macOS ARM64 · AppKit | 编译库和交互示例 | 此轮无本机窗口基线 | 交叉检查通过 | 仅编译 | [目标补验](maintenance-stage1.md#多平台) |
| M01–M04 / M08 | Linux x64 · Direct、GTK4、Lite | 分配置编译库和交互示例 | 此轮无本机窗口基线 | 三组交叉检查通过 | 仅编译 | [目标补验](maintenance-stage1.md#多平台) |
| M11 / M12 | Windows x64 · 后续默认配置 | 同一 Minimal 应用，含通用剪贴板 | Rust 默认 EXE 2,797,568 字节 | DirectWrite 默认 EXE 890,880 字节 | 减少 68.16%。可选 Rust 后端继续单独测试 | [窗口对照](../windows-runtime-footprint.md#最小窗口) |
| M11 | Windows x64 · 9 个单色图标 | 固定 DirectWrite，保持原始图形 | 动态 SVG 1,680,896 字节 | 预编译蒙版 1,075,200 字节 | 减少 605,696 字节，96 DPI 原生截图一致 | [同图对照](../windows-runtime-footprint.md#图标与文字的独立对照) |
| M03 / M10 | Windows x64 · 默认 DirectWrite | 5 个独立 release 进程，各预热 20 轮、创建关闭 100 次、隐藏恢复 200 次 | 各进程首个暖态检查点，增量上限 512 KiB | +344、+268、+332、+332、+292 KiB，首尾 GDI、USER 和内核句柄数量稳定 | 本场景 5/5 通过。保留历史 Rust 结果，未完成多窗口等其他场景 | [当前样本](../windows-runtime-footprint.md#窗口与内存) |
