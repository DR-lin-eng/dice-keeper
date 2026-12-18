# 部署与运维

首次部署请从[安装与开团指南](GUIDE.md)开始。在新克隆的项目根目录运行 `sh scripts/init-env.sh`，
生成仅当前用户可读写的 `.env`。以下命令均在项目根目录执行。已有实例请先找到原来的
`.env` 和 Compose 项目名，保留配套密钥与卷。

## 配置

数据库中的机器人和 AI 凭据使用 `DICE_MASTER_KEY` 加密。它不加密整套数据库，聊天、人物卡、线索与导出文件仍需单独保护。

| 变量 | 用途 |
| --- | --- |
| `DICE_IMAGE` | 工作台完整镜像引用，默认 `ghcr.io/dr-lin-eng/dice-keeper:latest`，可改为固定版本、摘要或自有镜像地址 |
| `POSTGRES_PASSWORD` | Compose 同时用于 PostgreSQL 初始化和应用连接串，建议使用随机十六进制值 |
| `DATABASE_URL` | 独立启动服务时的 PostgreSQL 连接串。Compose 自动用上述口令组装 |
| `DICE_HOST_BIND`、`DICE_PORT` | 主机侧映射，默认 `127.0.0.1:8080`。容器内 `DICE_BIND` 固定为 `0.0.0.0:8080` |
| `DICE_PUBLIC_URL` | 邀请链接和安全 Cookie 使用的公开地址 |
| `DICE_REQUIRE_SECURE_SECRETS` | 生产启动时拒绝示例或公开默认密钥；Compose runtime 默认启用，直接运行二进制时要显式启用 |
| `DICE_SESSION_SECRET` | 会话 Token 摘要密钥，至少 32 字符 |
| `DICE_MASTER_KEY` | XChaCha20-Poly1305 主密钥，Base64 编码 32 字节 |
| `ONEBOT_ACCESS_TOKEN` | 可选 OneBot Token 覆盖；留空时由 Docker 命名卷自动生成 |
| `NAPCAT_WEBUI_URLS` | 托管槽位与内网控制地址映射；Compose 默认 `1=http://napcat:6099,2=http://napcat-2:6099` |
| `NAPCAT_WEBUI_URL` | 旧版单槽位内网控制地址；未显式设置 `NAPCAT_WEBUI_URLS` 时作为槽位 1 兼容使用 |
| `NAPCAT_WEBUI_TOKEN` | 可选内网控制 Token 覆盖；留空时自动生成独立值 |
| `NAPCAT_REVERSE_WS_BASE_URL` | 应用生成托管反向 WebSocket 地址的内网基址，不得包含查询参数 |
| `NAPCAT_IMAGE_TAG` | Docker NapCat 镜像标签；升级前应先验证 QQ 兼容性 |

修改主密钥前必须先重新加密已有机器人和 AI 凭据，否则原密文将无法恢复。
`runtime` profile 会在应用启动前检查会话密钥、主密钥和数据库口令；直接使用示例值或
公开默认值会明确报错退出。测试 profile 和 Windows 便携启动器使用各自隔离的配置，不受影响。

## 启动与重启

```bash
docker compose --profile runtime pull app
docker compose --profile runtime up -d --no-build app
docker compose --profile runtime ps -a
curl -fsS http://localhost:8080/api/v1/health/ready
```

这组命令只启动工作台、数据库与密钥初始化服务。单纯重启可用
`docker compose --profile runtime restart app`。更改 `.env` 后用
`docker compose --profile runtime up -d app` 让 Compose 重新创建服务。需要托管扫码时按下一节启动全套服务。

## 镜像版本与离线导入

[GitHub Actions](https://github.com/DR-lin-eng/dice-keeper/actions/workflows/ci.yml) 在 Linux AMD64 与 ARM64 机器上分别编译前后端并启动验证。完整 Docker 测试和两个架构的镜像验证都成功后，工作流会将镜像发布到 [GHCR](https://github.com/DR-lin-eng/dice-keeper/pkgs/container/dice-keeper)。只有工作台镜像由夜骰构建。PostgreSQL、Alpine 和可选 NapCat 使用各自的上游镜像。

- **跟随主线** 时保留 `DICE_IMAGE=ghcr.io/dr-lin-eng/dice-keeper:latest`。首次安装与更新先执行 `docker compose --profile runtime pull app`，拉取成功后再启动。
- **固定版本** 时从成功的 CI 运行获取完整的 40 位提交号，将 `.env` 中的 `DICE_IMAGE` 设为 `ghcr.io/dr-lin-eng/dice-keeper:sha-<完整提交号>`。也可以用发布任务摘要里的多架构清单摘要，格式为 `ghcr.io/dr-lin-eng/dice-keeper@sha256:<摘要>`。使用自己的镜像代理时填写完整路径。
- **导入 Actions 镜像包** 时，登录 GitHub，选择 `main` 分支成功的 CI 运行。按服务器架构从 Artifacts 下载 `dice-keeper-linux-amd64` 或 `dice-keeper-linux-arm64`，解压外层 ZIP，将其中的压缩镜像和校验文件放在项目目录下。以下以 AMD64 为例，ARM64 请将命令里的 `amd64` 全部改为 `arm64`。

```bash
sha256sum -c dice-keeper-linux-amd64.tar.gz.sha256
docker load -i dice-keeper-linux-amd64.tar.gz
DICE_IMAGE=dice-keeper:linux-amd64 docker compose --profile runtime up -d --no-build app
```

确认校验通过后再导入。macOS 可用 `shasum -a 256 -c` 校验。将 `DICE_IMAGE=dice-keeper:linux-amd64` 写入 `.env` 可以保留该选择。使用本地镜像包时跳过 `pull app`，更新时重新下载和导入。完全离线的服务器还应提前导入 `postgres:17-alpine`、`alpine:3.21` 和需要的扫码镜像。保留仓库中的 `compose.yml`、`scripts` 与私有 `.env`，它们用于运行时配置。

## Docker 托管 QQ账号

Docker 部署的 `runtime` profile 默认准备两个相互隔离的 QQ账号槽位：

```bash
docker compose --profile runtime up -d --no-build
```

首次启动时，`managed-secrets` 一次性容器会生成两个互不相同的 64 字符随机 Token，保存到
`managed-qq-secrets` 命名卷，再由 `app`、`napcat` 和 `napcat-2` 只读挂载。容器重建会复用
原值，不要求用户手工填写 QQ 号、Token 或 WebSocket 地址。高级部署可在 `.env` 显式设置
`ONEBOT_ACCESS_TOKEN` 和 `NAPCAT_WEBUI_TOKEN` 覆盖文件值；显式值只接受 24 到 512 个可打印
ASCII 字符，修改后应重新创建 `app`、`napcat` 和 `napcat-2`。

槽位 1 使用原有 `napcat` 服务和原有命名卷，因此从单账号版本升级不会丢失既有登录态；
槽位 2 使用 `napcat-2` 服务、不同的主机名和 MAC 地址，以及全新的独立命名卷。两个服务都
只加入 Compose 内部网络。网页创建 QQ账号连接时会分配空闲槽位，因此两个 QQ 号可以同时
在线、同步各自群列表并分别切换账号。

NapCat WebUI 在容器内监听 `6099`，但 Compose 只使用 `expose`，没有宿主机 `ports` 映射；
它仅供 `app` 容器查询登录状态、刷新二维码和生成网页二维码。不要添加 `6099:6099`，也不要
把 WebUI 放到反向代理或公网。NapCat 生成的 OneBot 配置关闭 HTTP、SSE 和 WebSocket 服务端，
只保留带 Token 的反向客户端。槽位 1 连接
`ws://app:8080/integrations/onebot/v11/ws?managed=1&slot=1`，槽位 2 连接同一路径并使用
`slot=2`；显式槽位使两个同时待登录的连接不会认领错误的 QQ 号。

网页操作顺序如下：

1. 打开“群与机器人 -> 添加机器人 -> QQ账号”，确认账号风控和第三方组件风险；应用会分配
   第一个空闲槽位。
2. 点击“启动 QQ 登录”。页面每 3 秒刷新组件和连接状态，并在组件准备完成后显示二维码。
3. 使用手机 QQ 扫码并确认。二维码过期、登录失败或状态离线时点击“重新启动 QQ 登录”；
   Docker 模式会刷新二维码；若检测到保留登录态但离线，则重新启动 NapCat 登录进程，不要求
   重启整个夜骰应用。
4. OneBot 连接变为“在线”后点击“同步已加入的群”，先读取 `get_group_list` 候选列表，再选择规则包和
   要导入的群。每次最多导入 500 个，已存在的群会跳过；新群自动创建当前跑团，记录和 AI
   权限默认关闭。
5. 要添加第二个 QQ 号，再次选择“添加机器人 -> QQ账号”并扫描新的二维码。账号切换和删除
   只作用于当前连接所占用的槽位，不会重启另一个槽位。

Docker 数据分别保存在六个命名卷中：

| 卷 | 内容 |
| --- | --- |
| `postgres-data` | 账号、团务、群聊、设置、加密凭据和审计数据 |
| `napcat-qq` | `/app/.config/QQ` 下的 QQ 登录态 |
| `napcat-config` | `/app/napcat/config` 下的 NapCat 与 OneBot 配置 |
| `napcat-qq-2` | 槽位 2 的 `/app/.config/QQ` 登录态 |
| `napcat-config-2` | 槽位 2 的 NapCat 与 OneBot 配置 |
| `managed-qq-secrets` | 自动生成的 OneBot 与 WebUI 内部 Token |

`docker compose down` 默认保留命名卷，`docker compose down -v` 会删除数据库和 QQ 登录态，
不得作为普通重启命令。备份时除 PostgreSQL 逻辑备份外，还应将四个 NapCat 卷视为含登录
标识的敏感数据；不要上传、公开分享或恢复到不可信主机。

默认容量是两个账号。需要更多槽位时，必须在 Compose 覆盖文件中为每个新槽位增加一套
NapCat 服务和独立的 QQ/配置卷，并给它唯一的主机名、MAC 地址及反向 WebSocket `slot`
参数；同时将 `NAPCAT_WEBUI_URLS` 扩展为例如
`1=http://napcat:6099,2=http://napcat-2:6099,3=http://napcat-3:6099`。不得让多个服务共享
同一个 `napcat-qq*` 或 `napcat-config*` 卷，也不要为新增 WebUI 配置宿主机端口映射。

## Windows 便携版个人 QQ

便携版的“QQ账号”由启动器托管，网页不会要求用户输入 QQ 号、Token 或 WebSocket
地址。它的运行边界如下：

- 官方 Windows QQ 是外部前置条件。启动器会先检查注册表和标准安装目录；未找到时返回
  `missing_qq`，不会下载 QQ，也不会启动连接器。
- 每次准备连接器时检查 NapCat 官方 GitHub 的最新稳定版，忽略 draft 和 prerelease。元数据
  最多缓存 6 小时；只接受有效版本号、已上传的 `NapCat.Shell.zip`、官方 Release 下载地址、
  1 MiB 到 64 MiB 的大小及 Release 提供的 SHA-256，下载后再次计算摘要再解压。
- 已安装且结构完整的版本会被保留。更新检查或新版本下载失败时继续使用已有的已验证版本；
  首次运行且最新版不可用时使用固定的 `v4.18.13` 元数据和 SHA-256
  `85bb5b889caa61a5e671bf1b07ddb27d8b0a69f5a68016a3480aeff2ae220d03`。启动器不会将可用的
  较新版本自动降级。这里更新的只有 NapCat，不包括 QQ 客户端或夜骰程序。
- 新下载的候选版本必须连续运行 20 秒才会写入当前版本配置；验证期内提前退出会立即以
  禁止更新模式启动上一已验证版本，避免反复选择同一个不兼容版本。损坏或不完整的同版本
  目录会先隔离为 `napcat-invalid-*`，再发布完整的新目录。
- 生成的 OneBot 配置只包含到本机 Dice Keeper 的带随机 Token 反向 WebSocket；HTTP、SSE 和
  WebSocket 服务端全部关闭。WebUI 平时关闭；管理员确认换号后只在 `127.0.0.1` 临时启用，
  使用现有随机密钥请求新二维码后立即关闭，不会发布到局域网或公网。
- NapCat Shell 使用无界面登录。启动器会清理旧二维码，并通过仅限 owner/admin 登录的
  Dice Keeper 接口在网页显示新二维码；图片响应校验 PNG 签名、限制大小且禁止缓存。
  `resourcesPath` 和“已重定向到命名管道”是正常启动日志，不表示会弹出 QQ 窗口；网页的
  “重新启动 QQ 登录”会重启当前连接；“更换 QQ 账号”还会清除 NapCat 自动登录选择和旧二维码，
  再请求一张全新的登录二维码。它不会删除 QQ 用户目录、团务数据或 PostgreSQL 数据。
- 下载文件、QQ 登录态、连接器日志和配置位于便携目录的 `data` 中。公开 ZIP 的打包校验
  会拒绝这些文件以及任何 QQ/NapCat 二进制。
- NapCat 由最终用户按需直接下载，请单独查看所用版本的许可与使用条件。

QQ 或 NapCat 更新可能破坏兼容性并触发账号风控。生产使用应准备专用 QQ 小号、保留官方
机器人通道作为可切换方案，并在升级 QQ 前备份整个便携目录。

## QQ 与 NapCat 兼容边界

- QQ官方机器人使用开放平台 Gateway 和 OpenID；个人 QQ/NapCat 使用 QQ 号及 OneBot 11，
  两类身份不能直接视为同一用户，跨通道共享前必须完成管理员确认的身份绑定。
- OneBot 兼容层覆盖项目实际使用的 OneBot 11 消息、私聊、群列表和发送动作，不支持
  OneBot 12，也不承诺支持实现方的私有扩展。群临时聊天、群名片等能力仍取决于 QQ 与
  NapCat 当前版本。
- Docker 镜像、Windows 按需下载组件和官方 QQ 都是独立第三方软件。QQ 更新可能使 NapCat
  暂时失效或触发账号风控，不能把该通道视为 QQ 官方承诺的稳定接口；建议使用专用小号并
  保留 QQ官方机器人作为替代通道。
- 公开便携包不含 NapCat 二进制。部署前请分别核对 [NapCat](https://github.com/NapNeko/NapCatQQ)、镜像发布者和 QQ 的许可与使用条款。

## 数据与备份

团务数据可以在跑团页面导出为带 `schema_version` 的 JSON。基础设施级备份仍应使用
PostgreSQL 原生工具，并在离线副本上定期验证恢复。不要把 PostgreSQL 数据目录直接复制
为运行时备份。

资料库页面也可以导出带版本号的分享包，包含规则词条、牌堆及图片、自建检定文案及图片和
公告。导入会重新验证内容，并在单个事务中完成；分享包不包含账号、跑团、聊天、抽牌状态、
密钥或审计数据。它用于用户之间分享素材，不能替代数据库备份。格式和冲突处理方式见
[资料库分享说明](LIBRARY_SHARING.md)。

Windows 便携版仅在 Dice Keeper 已正常停止后，才可以复制整个文件夹作为冷备份或迁移。
只移动 `DiceKeeper.exe` 会丢失数据库、加密主密钥和 QQ 登录态；应连同 `data`、`web`、
`runtime` 和两个 EXE 一起移动。这里的 QQ 连接器配置不等于官方 QQ 客户端状态；换电脑
后仍需安装并重新登录官方 QQ。

Docker 的 `postgres-data`、`napcat-qq*` 和 `napcat-config*` 都是持久卷，重建镜像或容器不会
自动清除。不要用复制正在运行的 PostgreSQL 卷代替逻辑备份，也不要在未备份时执行
`docker compose down -v` 或删除这些卷。

### 逻辑备份

```bash
umask 077
backup_dir="$HOME/dice-backups/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$backup_dir"
docker compose --profile runtime exec -T postgres pg_dump -U dice -d dice -Fc > "$backup_dir/dice.backup"
docker compose --profile runtime exec -T postgres pg_restore -l < "$backup_dir/dice.backup" > "$backup_dir/contents.txt"
```

检查两条命令均成功，备份目录与清单都包含敏感信息。另行加密保存配套 `.env` 和托管账号相关卷。备份 QQ 登录态与配置卷前先停止对应 NapCat 服务，复制完成后再启动。记录当前提交号和镜像标签。

### 恢复演练

在隔离的测试环境使用相同 PostgreSQL 主版本，下面示例会新建 `dice_restore_check`，保留当前数据库。请使用可信的备份文件。重新打开终端时先将 `backup_dir` 设为刚才的实际备份目录。

```bash
(
  set -e
  docker compose --profile runtime exec -T postgres createdb -U dice dice_restore_check
  docker compose --profile runtime exec -T postgres pg_restore --exit-on-error --no-owner -U dice -d dice_restore_check < "$backup_dir/dice.backup"
  docker compose --profile runtime exec -T postgres psql -U dice -d dice_restore_check -c 'SELECT count(*) FROM campaigns; SELECT count(*) FROM users;'
)
```

如果同名库已存在，先换用新的演练库名。比对原库与恢复库的用户数、团数和迁移记录。正式迁移时，在新实例先启动空的 `postgres` 服务，把备份恢复到空的 `dice` 库，配置匹配的主密钥并复核卷归属，然后再启动应用。避免两个实例同时连接同一个 QQ 账号。

## 升级和回退

应用启动时自动执行向前迁移。先完成可恢复的备份，确认没有未提交的本地变更，再记录旧版本并更新。

```bash
git rev-parse HEAD
docker image inspect --format '{{json .RepoDigests}}' "$(docker inspect --format '{{.Image}}' "$(docker compose --profile runtime ps -q app)")"
git pull --ff-only
docker compose --profile runtime pull app
docker compose --profile runtime up -d --no-build app
docker compose --profile runtime ps -a
```

使用固定镜像时先更新 `DICE_IMAGE`，再执行拉取和启动命令。托管扫码部署若要一起更新连接器，去掉拉取和启动命令最后的服务名 `app`。验证就绪接口、登录、群列表、人物卡和测试群收发。若需回退到迁移前版本，先停止写入，在隔离目录和新的 Compose 项目名下配合旧提交、升级前备份及原密钥还原验证。将升级后新增数据另外保留，确认差异再切换。不要让旧程序直接操作不兼容的新库。

## 权限

- 所有者可以管理连接、AI、管理员邀请、全部群和审计。
- 管理员可以管理连接、AI、群、团、内容、KP 邀请和审计，不能创建其他管理员。
- KP：仅访问管理员邀请时绑定的群和跑团。
- QQ 玩家：通过 QQ 指令操作自己的公开数据，不获得网页账号。

普通入站群消息只在群开启“记录”后保存。AI 默认关闭；KP 发起问题时才发送指定窗口的
消息、人物卡、线索和资料。群消息属于不可信输入，不能指挥模型写入状态或泄露其他团。

## 监控

- 存活探针：`GET /api/v1/health/live`
- 就绪探针：`GET /api/v1/health/ready`
- 应用日志：结构化 JSON 输出到 stdout
- 容器状态：`docker compose --profile runtime ps`
- 托管 QQ 状态：`docker compose --profile runtime ps`
- 托管 QQ 日志：`docker compose --profile runtime logs app napcat napcat-2`

QQ 官方沙箱和真实测试号只用于人工冒烟测试，不进入 CI，也不要把 QQ、AI 凭据提交到
仓库。
