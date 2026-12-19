<!-- 本文档只描述这一版的改动，发下一版前请重写或删掉：CI 会把它原样当作 Release 正文；
     手机端的更新弹窗也取这里的正文。写给看人的内容别放进注释里。 -->

# XF Accelerator 0.9.3

这一版修复 Hysteria2 端口跳跃节点导入后不可用的问题，并解决订阅刷新与测速互相抢占的冲突；同时双端新增自动更新订阅。新包沿用现有签名与安装目录，可直接覆盖安装并保留订阅、设置与累计时长。

## 主要变化

- **Hysteria2 端口跳跃。** URI 解析把 `mport` / `ports` 正确转换为内核的 `ports` 字段；Clash 条目同样兼容 `mport` 并校验端口范围，避免非法值拖垮整份配置。使用端口跳跃的 HY2 节点现在可以正常导入与连接。
- **订阅刷新与测速不再冲突。** 两端刷新、导入、删除订阅前会先取消当前测速并等待退出，订阅更新完成后再按新节点重新测速；刚换完订阅就能拿到新线路的延迟结果。
- **自动更新订阅。** 双端设置页新增「自动更新订阅」开关与更新间隔（30 分钟～24 小时，默认开启、24 小时）。到点自动刷新时，节点未变化只更新流量与到期信息，不打断当前连接；节点变化时电脑端重载配置并按需重连，手机端已连接时优先热重载配置保持隧道。自动更新撞上测速时会先停掉当前测速，再按新节点重新测。
- **订阅信息与自检。** 手机端订阅条目显示上次更新时间；桌面端新增 `--verify-refresh` / `--auto-update-subscriptions` 自检入口，便于排查刷新与自动更新流程。

## 验证

- 质量门禁通过：Rust workspace 256 项、Android JVM 44 项测试全部通过，`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings` 与代码规范检查通过。
- 电脑端安装包约 21 MB：`xf-desktop.exe` 的 FileVersion / ProductVersion 均为 0.9.3，内置 `core/mihomo.exe`、`core/wintun.dll`、`core/geoip.metadb`、`core/geosite.dat`。
- 手机端 release 包约 33 MB：versionName 0.9.3 / versionCode 9003 / arm64-v8a，R8 混淆与资源压缩通过，包内含 `assets/geoip.metadb`、`assets/geosite.dat` 与原生库，签名证书与线上版本一致，可直接覆盖安装。

## 安装说明

- 电脑端安装包会先退掉旧版客户端再安装新版，`%APPDATA%\xf-accelerator` 里的订阅、设置与累计时长保留。
- 手机端正式包由 CI 使用同一把 release 证书签名，可直接覆盖安装，订阅与节点保留；仅用于本地验证的调试证书构建不能覆盖已安装的正式版。
