# Windows 便携版交付

默认交付物是单个 `DiceKeeper-Portable-x64.zip`。解压后只会得到一个同名目录，
内含启动器、Rust 服务端、管理网页和私有 PostgreSQL 运行时。用户无需安装
Docker、PostgreSQL 或 VC++ 运行库，也无需管理员权限。

双击 `DiceKeeper.exe` 后，启动器会在同目录 `data` 下初始化数据库和随机密钥，
选择未被占用的本机端口，然后自动打开管理页。同一目录不允许重复启动；二次双击
会直接打开已运行的页面。

使用可选的“QQ账号”前，Windows 必须已安装 QQ 官网提供的桌面版 QQ。启动器会先从
注册表和系统标准安装目录确认 `QQ.exe`；未找到时会显示“未检测到官方 QQ”，不会启动
NapCat。安装 QQ 后可直接回到网页重试。

首次启用流程：

1. 双击 `DiceKeeper.exe`，完成网页首设。
2. 打开“群与机器人”，选择“添加机器人 -> QQ账号”。
3. 确认第三方组件和账号风控提示，点击“启动 QQ 登录”。
4. 扫描网页中的二维码（启动器窗口也会显示，并自动打开为图片），在手机 QQ 确认登录后点击“同步已加入的群”
   导入已加入的群。

用户无需填写 QQ 号、OneBot Token 或 WebSocket 地址。启动器按需校验并下载 NapCat，首次下载失败时尝试固定回退版本 `v4.18.13`。公开 ZIP 不分发 NapCat 或 QQ。请单独查看第三方组件的许可。QQ 更新或第三方组件可能导致暂时失效或账号
风控，建议只用专用测试 QQ。

完整机器人指令随便携目录中的 `BOT-COMMANDS.md` 提供，源码版本位于
[`docs/BOT_COMMANDS.md`](../docs/BOT_COMMANDS.md)。

账号、人物卡、团务、群聊日志、设置和密钥全部随 `data` 目录移动。搬迁、备份或弹出
移动硬盘前，必须在启动器窗口按 Enter，并等待 `safe to move`。直接关闭窗口时
Windows Job Object 会回收子进程，但下次启动 PostgreSQL 可能需要执行崩溃恢复。
项目 AGPLv3 文本与 PostgreSQL 版权声明会一并放入便携目录；PostgreSQL 发行包中能找到的
额外 `LICENSE`/`NOTICE` 文件也会保留在 `runtime/postgresql/notices`。

首次启用 QQ账号后，`data/qq-connector` 和 `data/cache` 还会保存用户自行下载的组件、
连接器账号配置和日志，其中可能包含登录相关标识。这些内容只属于该用户的数据目录，不能
复制进公开发布包。官方 QQ 的安装和客户端登录状态由 QQ 自身管理，不随夜骰目录迁移；换
电脑后需要重新安装并登录 QQ。

在 Windows 上构建便携包：

```powershell
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --locked --release -p dice-server -p dice-windows-launcher
.\windows\build-portable.ps1 -PostgresRoot "C:\Program Files\PostgreSQL\17"
```

CI 会在真实 x64 Windows 环境检查三个 EXE 的 PE 架构，初始化便携数据库、启动服务、
检查就绪探针、安全停止，再生成 ZIP。CI 还会把最终 ZIP 解压到含空格的新路径重新运行，
验证它不依赖构建目录或系统 PostgreSQL。Docker 的 `windows-artifact` 目标只负责交叉编译
检查，不替代这个原生 Windows 冒烟测试。

## 可选安装器

Windows 产物是单个 `DiceKeeper-Setup-<version>-x64.exe`。安装器内含：

- 原生 `dice-server.exe`
- 已构建的管理网页
- 私有 PostgreSQL 运行时
- WinSW Windows 服务包装器

双击安装后，服务仅监听 `127.0.0.1:8080` 并自动打开浏览器。数据、密钥和日志保存在
`%PROGRAMDATA%\DiceKeeper`，升级不会覆盖数据。卸载程序默认保留 PostgreSQL 与数据，防止
误删跑团记录。

在 Windows 上本地构建：

```powershell
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --locked --release -p dice-server
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" windows\DiceKeeper.iss
```

`windows/vendor` 需要放入官方 PostgreSQL x64 安装器和 `WinSW-x64.exe`。该安装器需要本地准备并验证依赖。当前 CI 只生成便携 ZIP。Mac/Linux 可以先用 Docker 验证 Windows GNU 可执行文件：

```bash
docker build --target windows-artifact --output type=local,dest=dist/windows-cross .
```
