# File Studio · WinUI 3

正式 Windows 原生前端，使用 Windows App SDK 2.7.2、.NET 8.0.428、Mica 和 WinUI 3 控件。Explorer、Finder、Studio 共享文件浏览状态与 Rust 文件操作；保留仓库原 Win32 桌面及 `ui/` WebView2/Fluent 性能对照。默认通过进程内 P/Invoke JSON ABI 调用 Rust DLL，旧 stdio bridge 仅用于对照。主项目不需要额外的 CLI 子命令。

## 构建与运行

在 Windows x64、已有 Rust MSVC 工具链的环境下，从 `winui/` 执行：

```powershell
.\scripts\build.ps1 -InstallSdk
.\bin\Release\net8.0-windows10.0.19041.0\win-x64\FileStudio.WinUI.exe
```

脚本仅在项目 `.tools/` 下载并验证微软官方 SDK ZIP（SHA-512 固定），NuGet 和 CLI home 也使用项目内目录，不需要管理员权限或修改系统 PATH。依赖首次还原需要网络。无需 Visual Studio：2.7.2 包提供独立 MSIX/PRI 构建工具，应用采用 unpackaged、self-contained。此前 1.7.260224002 的构建受缺少 VS PRI 任务阻塞，直接禁用 PRI 会造成实际启动 XAML 资源错误，未作为验收结果。

已有本地 SDK/依赖可使用 `.\scripts\build.ps1 -SkipRestore`。输出为完整运行目录，不能只复制 EXE。

```powershell
$exe = ".\bin\Release\net8.0-windows10.0.19041.0\win-x64\FileStudio.WinUI.exe"
& $exe --shape explorer "D:\code"
& $exe --shape finder "D:\code"
& $exe --shape studio "D:\code"
& $exe --picker open "D:\code" "D:\picker-result.json" --ext md
```

无目录参数的首次启动展示引导；`--skip-onboarding` 用于测试，不会自动保存 onboarding 完成状态。Picker 支持 `open|save|folder|path`；open 可加 `--multiple`，save 可加 `--name`，类型可重复传入 `--ext`。结果路径须不存在；成功后以 UTF-8 原子发布 v1 JSON 并退出 0，取消为 1，不创建待保存的文件内容。

## 实现与边界

- WinUI TabView、BreadcrumbBar、CommandBar、原生虚拟化 ListView、ContentDialog、InfoBar、菜单、快捷键、两窗格、三视图、详情、收藏、命令搜索；Finder 列显示父目录、当前目录、所选子目录/文件元信息，Studio 动态选区操作岛。
- 首启：直接使用或浏览形态、七个套餐、十一项已接入官方插件的开关、外观。不自动启动全盘索引或授予后台权限。
- 原生 Rust DLL：目录快照按 256 项分页、导航、创建、重命名、回收、剪贴板、预检传输、持久队列、撤销/重做、日志、取消、暂停/恢复及 picker。独立非模态任务中心共享宿主。SQLite v3 逐项记录传输准入及结果；重启后明确重新预检尚未开始的项，满足严格条件的失败普通文件可单独重新入队。已开始但结果不确定的项只供检查，不进行盲目重放或字节级续传。
- 插件真实入口包括空间/查重、SQLite FTS5 文件名索引、目录比较、暂存台、批量重命名、ZIP、占用诊断、应用清单、集合与工作空间、图片/PDF/音视频、开发者工具。详细能力限制参见 `../docs/plugin-runtime.md`。归档、媒体和 AV 工作进程随构建部署，按需启动，不应只复制主 EXE。
- 自有配置与日志位于 `%LOCALAPPDATA%\FileStudio\WinUI`，测试可以通过 `FILESTUDIO_WINUI_DATA_DIR` 指定绝对独立目录。Picker 使用独立临时数据目录。

## 原生验证

```powershell
python scripts\bridge-smoke.py
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\native-smoke.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\native-smoke.ps1 -Interactive -IncludeWin32 -RepeatCount 2
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\native-smoke.ps1 -OnlyInteractive
```

原生脚本创建独立夹具和配置，实际启动 release EXE，通过 Windows UI Automation 获取真实窗口与项目行，抓取 PrintWindow 截图。Interactive 额外运行引导、Picker、鼠标点击和 F2 实际改名、暗色与最小窗尺寸；会短暂操作测试窗口及移动鼠标，请不要同时操作该窗口。IncludeWin32 用独立 LOCALAPPDATA 测旧版，RepeatCount 控制三种形态的顺序重复运行。结果位于 `test-results/native-*/report.json`，以及同目录 PNG。不使用 WebView 或浏览器 CDP。

指标：进程启动调用到获得 HWND、到 UIA 能识别项目行的时间；空闲 8 秒采样父进程及全部子进程的 PrivateMemorySize64（私有提交量）与 WorkingSet64 之和（可能重复共享页）。默认 DLL 不额外启动 bridge 进程，旧 stdio 对照包含 Rust bridge 与 conhost。不是峰值、实际首次显示的像素时间，也不是经过重启/清缓存的严格冷启动。firstListMarker 只证明 Core 返回数据并完成列表更新；可选 startup-*.jsonl 记录构造、资源、窗口、DLL 和列表阶段。

### 首轮真实数据（2026-12-16）

| 形态 | HWND/ms | 列表 UIA/ms | 私有提交/MiB | 工作集之和/MiB |
|---|---:|---:|---:|---:|
| Explorer（首轮） | 3304 | 4417 | 72.29 | 185.68 |
| Finder（顺序启动） | 394 | 983 | 68.27 | 172.34 |
| Studio（顺序启动） | 810 | 1399 | 67.51 | 174.19 |
| Tauri（初始，无 CDP，上一轮） | — | — | 258.06 | 406.13 |

原始报告与截图：`test-results/native-5297a5f4/`。WinUI 私有提交量相较 Tauri 初始样本减少约 72%–74%，但两者并非严格同一启动缓存状态，且 WinUI 未达到 PRD 50 MB 极简/500ms 冷启动伸展目标。实际软件的继续优化与最终框架选择应结合重复测量，而非仅凭一次启动。

初次交互报告 `test-results/native-18304bde/`：首启选择 Studio 并保存配置，真实鼠标及 F2 重命名文件通过，120 DPI 下最小窗口 1125×650 像素；Picker 返回正确的 UTF-8 v1 JSON 并退出 0，第一次脚本使用 Windows PowerShell 默认 ANSI 读取造成误判，已改 UTF-8。最后修正命令栏左对齐、暗色标题栏/内容区/地址栏、缓存 Finder 列恢复及 DPI 感知最小尺寸。

### 修正后复测（stdio bridge）

| 形态 | HWND/ms | 列表 UIA/ms | 私有提交/MiB | 工作集之和/MiB |
|---|---:|---:|---:|---:|
| Explorer | 733 | 1348 | 73.74 | 179.14 |
| Finder | 507 | 953 | 73.47 | 178.44 |
| Studio | 482 | 1035 | 73.42 | 178.82 |
| 旧 Win32（同夹具） | 164 | 未识别 | 11.80 | 36.89 |

完整数据与截图：`test-results/native-2b6044fe/`。首启、Picker JSON、实际鼠标/F2 改名、120 DPI 最小窗口测试均通过；暗色截图人工复核为深色标题栏及内容区，命令栏左对齐。旧 Win32 截图确认 12 项真实内容，但 UIA 未识别对应项目行，因此不填造列表时间。交互后 WinUI 私有提交 87.27 MiB、工作集之和 194.89 MiB。该数据来自 stdio bridge 实现，后续替换 Native DLL 桥接后必须重新测量。

### 正式 Native DLL 实测（2026-12-16）

| 形态 | HWND/ms | 文件行 UIA/ms | 私有提交/MiB | 工作集/MiB |
|---|---:|---:|---:|---:|
| Explorer | 707 | 1108 | 70.39 | 162.48 |
| Finder | 522 | 892 | 71.25 | 163.54 |
| Studio | 478 | 1044 | 69.79 | 162.36 |
| Explorer-2 | 509 | 1042 | 70.70 | 163.06 |
| Finder-2 | 464 | 923 | 74.37 | 166.58 |
| Studio-2 | 508 | 1045 | 70.37 | 162.66 |

本机报告 `native-6987dd6e`；六次只有一个主进程，120 DPI，空闲 8 秒。并非系统重启后冷启动 p95；仍未达到极简 50 MB 与实际列表可交互 500 ms。正式非模态任务中心及真实运行中断恢复实测见 `native-f773ea2e`、`native-b705b5b9`。最新队列 GUI 回归通过重启预检、独立窗口浏览、177 个未开始项重新入队、失败文件重试及晚到冲突保护。
