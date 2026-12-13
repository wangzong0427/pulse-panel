# Pulse Panel

Windows x64 · VK03 / MCVKC03 · Rust + Win32

从 Releases 下载 Windows x64 ZIP，完整解压后双击 PulsePanel.exe 启动。默认本地预览，每秒采样一次。选择琥珀青、蓝紫或单色，设置横向或横向翻转，拖动亮度滑块调节像素亮度。设置保存在 exe 旁的 PulsePanel.ini。恢复默认会重置这三项。窗口最小化且未连接时暂停采样。

## 托盘和启动

关闭或最小化会隐藏到系统托盘，已连接的屏幕继续刷新。左键打开，右键可切换连接、开机启动或彻底退出。托盘添加失败时保持普通窗口行为。打开“开机启动并连接”后，程序用当前用户的 Run 启动项以 --tray 方式登录启动，尝试连接，设备尚未就绪时在前 30 秒内重试。默认关闭。切换程序路径前请先取消启动项。恢复默认只重置显示设置。

## 连接设备

使用原机 libusb0 驱动。先从托盘退出 MythCool，然后在窗口中点击“连接机箱屏”。连接时检查冲突进程、设备标识、芯片、端口、EDID 型号及分辨率，匹配后初始化并发送画面。断开后停止发送，可能保留最后一帧。恢复原软件前先断开连接。尚未目视核对物理屏幕，连接时可能出现短暂黑屏。不要同时启动多个控制程序。

## 读数

Windows 提供全机 CPU 负载、各核心报告频率的最大值、物理内存和本地时间。频率不代表实时有效频率。NVIDIA NVML 读取第一个 GPU 的温度、负载、功耗和核心频率。CPU 功耗由 Windows PDH 的 \Energy Meter(RAPL_Package0_PKG)\Power 采集，毫瓦换算为瓦，不叠加核心分项。温度来自技嘉 EasyTuneEngineService 标记为 CPU 的主板传感器，不等同于逐核温度。缺失或过期时主值回退为负载。负载曲线最多保留 60 个样本。亮度为软件调节，未修改硬件背光等级。未实现触控操作。

## 网速和游戏帧率

右下角的 ↓ 和 ↑ 分别显示下载和上传。按在线物理网卡的字节计数差及实际采样时间合计，含局域网流量。单位按十进制自动切换 KB/s、MB/s、GB/s。首次采样、暂停过久或计数不可用时显示 --。

普通启动和托盘启动时，默认同时开启游戏帧率与 CPU 温度监控，两项共用一次 Windows 管理员授权。取消授权后仍可使用其他读数，可在窗口内分别重试。主窗口保持普通权限，独立的帧率采集进程使用 Windows ETW，无需安装其他软件。点击已启用的游戏帧率按钮可关闭本次监控，下次启动会再次默认开启。只在有候选游戏时收集图形事件，不写入跟踪文件。CPU 温度和帧率可独立启用。

检测前台全屏窗口、常见引擎窗口和游戏安装目录，确认持续提交帧后，右上角从时钟切换为 FPS。切走或退出后恢复时钟，切换进程会重置统计。按 DXGI / Direct3D 9 主交换链的 Present 调用计数，未覆盖所有 Vulkan、OpenGL 或窗口化游戏，部分全屏应用也可能被识别。帧生成、丢帧等情况下读数可能与最终显示帧率不同。

- FPS 取最近约 1 秒的提交帧率。
- AVG 取最近最多 5 秒的总帧间隔数除以总耗时。
- 1% LOW 取同一窗口内最慢 1% 帧间隔的平均值再换算为 FPS。少于 100 个间隔时显示 --。

## CPU 温度

保留同次构建的 PulsePanel.exe 与 PulsePanel.Sensor.exe 在同一目录。主程序校验组件内容，未知版本不会启动。启动时自动尝试读取，失败后可点击“启用 CPU 温度监控”重试。主窗口以普通权限运行，帧率采集进程和温度组件需要管理员权限。最小化到托盘时无需重复授权。组件按秒读取，主程序退出后跟随退出，不注册新服务。需要现有的技嘉 EasyTuneEngineService 和 .NET Framework 4.x。

## 构建

在本目录使用 Rust 2024 和 Windows MSVC 工具链。依赖 .NET Framework 4.x 的 csc.exe、windows-sys 和 Windows SDK 的 rc.exe，build.rs 生成多尺寸图标并嵌入程序。可用 RC 环境变量指定 rc.exe 路径。

- cargo run --release 启动窗口。
- cargo run --release -- --snapshot 输出实时数据快照到 outputs/live.bmp 及 outputs/window.bmp，采用短间隔采样。
- cargo run --release -- --demo 输出日常和游戏模拟画面到 outputs/preview.bmp 和 outputs/game.bmp。
- 在有 ETW 权限的终端运行 cargo test live_session -- --ignored --nocapture，可使用隐藏的 D3D11 窗口验证帧率采集。
- cargo test physical_meter -- --ignored --nocapture 实测 CPU 封装功耗。程序未启动时，运行 PulsePanel.exe --check-tray 可测试托盘隐藏和恢复。
- cargo test 运行离线测试。进程冲突测试使用测试进程自身，不需要启动原软件。
- cargo clippy --all-targets -- -D warnings 检查代码。
- design/build.ps1 重新生成旧版 HTML 设计稿。实际程序不依赖浏览器。
- src/usb.rs 和 src/transport.rs 实现硬件连接及帧发送，协议参考见 outputs/protocol.md。

## 自动发布

向 GitHub 推送任意新标签都会触发 Windows x64 构建。普通分支推送和删除标签不会发布。测试和压缩包校验通过后，工作流以原标签创建 GitHub Release，自动生成发布说明，并附上 ZIP 和 SHA-256 校验文件。请使用新标签发布新版本，工作流不会覆盖已有 Release。

例如，确认 main 包含要发布的提交后，可使用以下命令发布 v0.4.1。

```sh
git tag -a v0.4.1 -m "Pulse Panel v0.4.1"
git push origin refs/tags/v0.4.1
```

在 Windows 上使用 PowerShell 7 执行 `./scripts/package.ps1 -Tag local` 可在 dist 目录生成相同结构的安装包，不会创建标签或发布版本。
