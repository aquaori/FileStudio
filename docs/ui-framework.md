# File Studio UI 框架评估与可运行前端

## 选择与边界

**最终产品路线（2026-12-16）：WinUI 3。** 正式实现位于 `winui/`，Windows App SDK 2.7.2、.NET 8、进程内 Rust DLL；构建、运行和实机指标见 [WinUI README](../winui/README.md)。原 Win32 和 Tauri 保留作对照。下文为此前候选比较的历史记录，不再作为框架决策或当前功能状态。

候选实现位于 `ui/`，保持原 Rust 核心及原 Win32 程序不变。使用 Tauri 2 + Windows WebView2 作为宿主、Microsoft Fluent UI React v9 作为组件库。按钮、输入、工具栏、菜单、对话框、主题、开关、反馈等直接复用 Fluent 组件；文件行、虚拟列表、分栏、地址路径和产品布局使用少量专用组件。没有 Electron、内嵌 HTTP 文件服务器、Node 桌面运行时或浏览器模拟文件系统。

| 方案 | UI 与集成 | 当前取舍 |
| --- | --- | --- |
| WinUI 3 / Windows App SDK | 原生 Fluent 控件、系统主题、无障碍与窗口集成成熟 | 最值得比较的 Windows 专用候选，但本机无 .NET SDK（仅 runtime），采用 C++/WinRT 也需要 Windows App SDK/XAML 工程、部署和 Rust FFI 适配。尚未实现/实测，不推测其性能。 |
| 原 Win32 | 已有 Rust 文件系统与 Shell 集成；运行时小 | 原 UI 的控件和布局维护量高，继续保留作功能/性能基线。 |
| Tauri 2 + Fluent UI React | 复用已安装 WebView2 与官方 React 组件，Rust path dependency 直接接入核心 | 已实现可构建候选。WebView2 子进程及 JS 堆必须纳入预算，不能把宿主 EXE 大小或 Rust 进程单独的内存视为产品总成本。 |

参考：[Fluent UI React v9](https://react.fluentui.dev/)、[Tauri 2](https://v2.tauri.app/)、[WinUI 3](https://learn.microsoft.com/windows/apps/winui/winui3/)。

## 实际接入

Rust 宿主通过 Tauri 类型化 IPC 调用原核心。目录枚举在阻塞任务线程执行，排序、过滤、隐藏文件、逐项错误处理由核心/宿主提供；React 文件行和插件结果列表只渲染视口内及少量预取项。目录列表仍一次性跨 IPC 传输，超大目录需后续实现流式分页、减少序列化和缓存。

- Explorer 主界面：位置、驱动器、地址栏、前进/后退/上一级、刷新、筛选、标签页、双窗格、文件详情、三种视图、收藏、选择恢复、命令搜索、主题、密度。Studio 提供入口轨道与选区操作岛。两者共享目录、标签和选择状态；Finder 尚未实现为独立形态。
- 写操作：新建空文件和目录、重命名、系统回收站、原生文件剪贴板、双窗格复制/移动。传输预检冻结来源及目标身份；只允许跳过冲突或保留两者；确认后执行，检查可见选区、源对象身份、目标冲突。任务取消、结果和日志历史来自现有核心。撤销/重做受当前核心安全策略限制。未提供永久删除入口。
- 五个官方插件直接接入 `OfficialRuntime`：空间分析、范围搜索、目录比较、文件暂存台、批量重命名。默认不启用；从设置启用，已启用入口出现在侧边栏。状态来自宿主，扫描仅在明确指定的范围和调用时发生，未生成全盘索引。批量重命名必须先预检，再确认；当前 UI 限制每批 100 项。插件列表显示实际初始化次数而非静态模拟。
- 默认数据存放 Tauri 本地应用数据目录，可通过 `FILESTUDIO_UI_DATA_DIR` 指定独立绝对路径用于原生测试/便携配置。文件操作日志、插件设置与 WebView 的本地外观设置分别管理。

## 构建与原生验收

本机 Node 24、npm 11、Rust MSVC、WebView2 已具备；进入 `ui/` 后执行：

```powershell
npm ci
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
npm run build
npm run desktop:build
npm test
```

产物 `ui/src-tauri/target/release/file-studio-ui.exe`，可直接打开，也可通过首个命令行参数指定绝对目录。原生烟测脚本 `ui/scripts/native-smoke.mjs` 创建独立测试目录和数据目录，启动发布版应用，以 WebView2 的本地 CDP 驱动真实界面，验证实际磁盘文件并保存截图与 JSON。它不会使用浏览器 mock 替代文件操作。测试目录位于 `ui/test-results/native/run-*/`，不提交测试生成的文件。

## 性能口径

PRD 32.1 冷空闲极简/日常/完整套餐的 50/100/150 MB 为伸展目标，冷启动到可交互 ≤500 ms。必须按整个进程树分别统计私有提交和工作集；工作集相加可能重复计入共享页面，不能当作独占内存。烟测使用独立新 WebView2 profile、首次目录真实渲染、3 秒稳定空闲及实际使用后的进程树；CDP 启动及采样开销需注明，因此仅作候选筛选，不是正式 S0 p95。

### 2026-12-16 本机实测

| 场景 | 进程数 | 私有提交 MiB | 工作集相加 MiB |
| --- | ---: | ---: | ---: |
| 不开启 CDP、新独立 profile、单文件目录、空闲 8 秒 | 7 | 258.06 | 406.13 |
| CDP 烟测初始列表、五插件均关闭 | 7 | 274.03 | 436.00 |
| CDP 烟测使用后（启用空间分析、范围搜索，执行扫描和双窗格复制） | 7 | 355.73 | 536.45 |
| 最终发布版自动烟测初始列表 | 7 | 228.18 | 415.91 |
| 最终发布版自动烟测使用后 | 7 | 362.77 | 519.99 |

不带 CDP 的窗口句柄出现约 185 ms，**并非真实内容可交互时间**。原生宿主约 11.9 MiB 私有提交，其余主要来自六个 WebView2 子进程。即使在不打开开发者工具的基础配置，整个树也明显超过 PRD 内存预算；Tauri 只能作为当前可运行界面候选及视觉参考，尚不能作为通过性能门槛的最终技术选择。建议继续制作 WinUI 3 原生对照并使用同一目录、同一口径比较，而不是只针对 Rust 宿主数字进行优化。

真实发布版原生烟测（PowerShell 启动、CDP attach）通过目录读取、实际文件重命名、空间分析、递归范围搜索、预检确认后的双窗格复制五项，无页面错误。截图及报告见 `ui/test-results/native/run-Z7OAek/`，无 CDP 基线报告见 `ui/test-results/native/no-cdp-baseline/report.json`。这些截图是实际 WebView2 客户区，未包含系统窗口边框。首次自动 Node spawn 烟测退出码 0xc0000409，手动 PowerShell 启动及 attach 通过；自动启动脚本随后改为 PowerShell 启动。

最终发布版 `npm run desktop:build` 和 `npm test` 均成功，自动烟测同样通过全部五项，页面错误为零，报告与新截图见 `ui/test-results/native/run-QD4oXi/`。从 PowerShell 启动调用至 CDP 验证真实文件列表的单次时间为 1557 ms，包含启动脚本、CDP 轮询/连接开销，仍不能直接当正式启动 p95。其余三个插件已经接入真实核心但尚未完成原生端到端交互验收。

尚未进行完整的多套餐长期空闲、GPU 专属资源、共享映射、压力回收、冷/热路径 p95、辅助技术/拖放/Shell 扩展兼容性验收。即使构建或烟测通过，也不能宣布达成整个 PRD 或 50 MB 目标。
