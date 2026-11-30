<!-- deep-ptc:project-cards v1 next=R1,F4,Q1 -->
# Project cards

> Maintained by Deep PTC in DeepSeek Harness: edit in a Deep PTC conversation, view 特点卡片 / Project cards.
> User-approved settings guide this project. Features and requirements are records that can be checked and corrected.

## 功能记录
<!-- card id=features kind=features rev=2 updated=2026-11-30T17:30:26.947Z -->

- **F1** 手机控制中心磁贴（MihomoTileService）：点一下开/关加速，不打开 App；状态 ACTIVE/INACTIVE + 副标题；首次未授权时拉起 App 自动连接；长按经 QS_TILE_PREFERENCES 直接进 App。真机（Android 17）已验证点击开关与长按。
- **F2** 加速范围由入口决定（手机端+电脑端）：代理页/控制中心磁贴=全局代理，游戏页=只加速选中游戏；电脑端游戏分流以 MATCH,DIRECT 收尾，手机端按 addAllowedApplication 收包名。已删除「加速范围」开关与 accelScope 字段。真机验证：全局连接放行全部 uid，游戏连接只放行目标游戏 uid。
- **F3** 修复：全局代理连接时游戏页误显示某游戏「正在加速」——判断改为 scope=game 且该游戏在加速列表里；全局时显示中性文案，点「立即加速」会切换为游戏模式。
