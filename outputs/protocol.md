# MCVKC03 机箱屏通信笔记

## 证据和边界

本机 Windows 枚举到 345F:9132 的 MI_03（MS USB Display，oem95.inf，libusb0.sys）及 MI_00（HID），另有 374A:A401 HID。MythCool 的多份 MSDisplayAddon 日志出现 MCVKC03。普通显示器列表中没有该屏。触控设备的归属由公开实现匹配，未实际触摸验证。

本机 MSDisplayAddon.node SHA-256 为 841EFB19882FA6C628CF0698A4A719FFDAEFD860B1E8D000E5203CCF6352D8BC。用本地扫描脚本和 [REA printableAscii](https://github.com/morluto/rea/blob/main/src/domain/printableAscii.ts) 读取字符串，文件偏移 0x92ED4 为 MSDisplaySetVideoParam 错误信息，0x96260 为 CMSDisplay::DisplaySendPicture，0x9E53C 为 EDID 读取提示，0x9EF38 为 libusb_bulk_transfer 日志。插件还支持其他屏，不能仅凭 RGB565 字符串判断本机格式。

以下字节来自 [vk03-panel 的 Windows 传输层](https://github.com/Archibald-Lewis/vk03-panel/tree/0bc3bcd76aa4cddee58937457fbdd3b488083e8b/windows/src/VK03Panel.Core/Transport)，属于同型号兼容方案。没有捕获 MythCool 实时数据，也未对本机发送控制命令。数值字节均以十六进制表示，时间和长度为十进制。

## 设备识别与控制

1. 显示接口号 3，Bulk OUT 端点 04。控制走同一 VID/PID 的 HID Feature。按 HidP_GetCaps 返回的 FeatureReportByteLength 分配 L 字节，首字节 00，负载从偏移 1 开始，最多 L−1 字节，其余补零。
2. 读寄存器用 SetFeature 发送 B5 AH AL，接着 GetFeature，从 L−5 起取 4 字节。写单字节用 B6 AH AL VV。AH、AL 为地址高低字节。
3. 先核对 F000 前三字节 B7 16 0A，0030 返回值第二字节为端口 5 或 6。C000 起每次地址递增 4，读取 128 字节 EDID，校验头、字节总和模 256 为零、型号 MCVKC03、首选时序 360×960。任何不匹配均停止，不套用以下初始化。
4. 背光开关读改写保留其他位。端口 5 用 F507 的掩码 02，清位开，置位关。端口 6 用 F005 的掩码 10，置位开，清位关。

## 参考初始化时序

每个带状态地址的操作等待指定毫秒后，每 4 ms 读取状态首字节，归零后继续，超时 1.5 秒停止。表中不含 Windows 的报告 ID。

|顺序|负载或动作|状态地址|等待 ms|
|---|---|---|---|
|1|A6 03 03|C558|20|
|2|B6 DE EE 01|—|—|
|3|A6 07 01|C454|120|
|4|A6 05 00|C555|20|
|5|关背光|—|—|
|6|A6 01 07 80 04 38 22 00|C555|20|
|7|A6 02 81 00 07 80 04 38|C557|20，成功再等 50|
|8|A6 01 01 68 03 C0 11 00|C555|20|
|9|A6 02 A0 00 01 68 03 C0|C557|20|
|10|A6 04 01|C555|20|

第 6、7 步是参考程序的中间模式，必要性未经独立验证。

## 刷帧

- 8 字节头 FF 00 00 00 00 16 83 C0。最后 3 字节为两个 12 位大端字段，宽 360、高 960。
- 1,036,800 字节逐行 BGR888，所有通道值 FF 降为 FE。横屏 960×360 转原生坐标时，输出 (x,y) 取源 (y,359−x) 或 (959−y,x)，取决于安装方向。
- 8 字节尾 FF C0 00 00 00 00 00 00。共 1,036,816 字节。按最多 524,288 字节写入，正常第二段 512,528 字节。短写按实际数推进，零或负返回停止。参考程序末尾尝试零长度包，失败仍可触发。
- HID 提交 A6 00 ID 64 00 00 00 00，ID 依次 01、00 交替。第一次提交后开背光，再发 A6 05 01，等待 20 ms 后查 C555。
- [帧编码来源](https://github.com/Archibald-Lewis/vk03-panel/blob/main/windows/src/VK03Panel.Core/Rendering/BgrFrameEncoder.cs)

## 触控与验证

[参考触摸格式](https://github.com/Archibald-Lewis/vk03-panel/blob/main/windows/src/VK03Panel.Core/Touch/TouchParser.cs) 为报告 ID 01，随后最多 5 个 6 字节触点。每个触点为标志位（最低位表示按下）、触点编号、X 和 Y 两个小端 u16，范围 0 至 4096。31 字节裸负载省略 ID。附带 Rust 示例只取第一触点，坐标未做屏幕旋转。

在项目根目录执行 cargo test 运行离线测试。协议实现在 src/protocol.rs，USB 收发见 src/usb.rs 和 src/transport.rs。后续实机验证应先让原程序释放设备，核对芯片和 EDID，再验证单帧色条、方向和触摸。亮度调节、固件功能及原版精确时序未验证。
