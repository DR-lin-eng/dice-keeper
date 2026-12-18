# 夜骰 · Dice Keeper

自托管的 QQ 跑团骰娘和 KP 工作台。玩家在群里掷骰、车卡和抽牌，主持人在浏览器里管理团聊、人物卡、线索、NPC 和数值变更。

[**项目主页与试骰**](https://dr-lin-eng.github.io/dice-keeper/) · [操作指南](https://dr-lin-eng.github.io/dice-keeper/guide.html) · [命令手册](https://dr-lin-eng.github.io/dice-keeper/commands.html) · [Windows 便携版](windows/README.md) · [资料库](https://dr-lin-eng.github.io/dice-keeper/library.html) · [部署运维](https://dr-lin-eng.github.io/dice-keeper/operations.html)

## 第一次启动

[GitHub Actions](https://github.com/DR-lin-eng/dice-keeper/actions/workflows/ci.yml) 编译并测试 Linux AMD64 和 ARM64 镜像，发布至 [GHCR](https://github.com/DR-lin-eng/dice-keeper/pkgs/container/dice-keeper)。部署端只需 Docker Compose、Git、OpenSSL 和 `sh`，无需本地编译。

```bash
git clone https://github.com/DR-lin-eng/dice-keeper.git
cd dice-keeper
sh scripts/init-env.sh
docker compose --profile runtime pull app
docker compose --profile runtime up -d --no-build app
docker compose --profile runtime ps -a
```

等待应用健康后，打开 [http://localhost:8080](http://localhost:8080)，先在本机创建站点所有者。脚本生成的 `.env` 包含数据库密码、会话密钥和加密主密钥，请加密备份。已有实例保留原配置。手工设置时请参考 [.env.example](.env.example)，换掉全部占位值。

默认镜像是 `ghcr.io/dr-lin-eng/dice-keeper:latest`。如需固定提交、使用镜像代理或从 Actions 导入镜像包，请看[镜像版本与离线导入](docs/operations.md#镜像版本与离线导入)。

这里先启动工作台、数据库和密钥初始化服务。可以直接按[演练步骤](docs/GUIDE.md#首次登录与演练)创建虚构群和人物卡，无需 QQ 或 AI 凭据。

## 选择接入方式

| 接入方式 | 操作 |
| --- | --- |
| QQ 官方机器人 | 在“群与机器人”添加 AppID 和 ClientSecret，在测试群 @ 机器人发送 `.help`，再同步已观察群 |
| 个人 QQ 账号 | Docker 用户用 `docker compose --profile runtime up -d --no-build` 加载两个托管槽位，Windows 用户先安装桌面版 QQ。确认第三方组件风险后在自己的工作台扫码 |
| 外部 OneBot 11 | 配置独立 Token，预先登记机器人 `self_id`，使用[带认证的反向 WebSocket](docs/GUIDE.md#外部-onebot-11) |

托管扫码依赖第三方组件，可能受到版本兼容和账号风控影响。请先了解各组件使用条款。不要对公网开放 6099、数据库或未完成首设的工作台。

## 开团速查

| 想做什么 | 示例 |
| --- | --- |
| 掷两颗六面骰并加 3 | `.r 2d6+3` |
| 侦查检定 | `.ra 侦查 65` |
| COC 7 奖励骰与惩罚骰 | `.rb 侦查 65 1`、`.rp 侦查 65 1` |
| 暗骰 | `.rh 1d100 侦查`。OneBot 尝试私发，官方通道由 KP 在工作台查看 |
| 建卡与查看 | `.st new 林恩 hp=12 san=63 侦查65`、`.st show` |
| SAN 与成长 | `.sc 0/1d6`、`.en 侦查` 会影响角色数值 |
| 团队、线索和记录 | `.team list`、`.clue list`、`.log status` |
| 牌堆与身份模板 | `.draw`、`.persona list` |
| 查看响应状态 | `.bot status` |

支持通用骰和 COC 5、6、7 分版规则。导入群时自动创建活动团。普通群消息记录与 AI 默认关闭，开启前请征得参与者同意。使用兼容 OpenAI 接口的副驾会把上下文发送给配置的服务，数值建议由 KP 确认。

## 项目结构

| 目录 | 内容 |
| --- | --- |
| `crates/domain`、`crates/application` | 骰点、规则、指令、业务接口与权限 |
| `crates/infrastructure`、`crates/server` | PostgreSQL、消息适配、AI、Axum API 和 WebSocket |
| `frontend` | React、TypeScript 和 Vite 工作台 |
| `migrations` | SQLx 管理的 PostgreSQL 迁移 |
| `crates/windows-launcher`、`windows` | 便携启动器、打包与验收 |
| `docs`、`site` | [操作指南](docs/GUIDE.md)、[机器人命令](docs/BOT_COMMANDS.md)、[备份与恢复](docs/operations.md)、[资料分享](docs/LIBRARY_SHARING.md)和 Pages 静态站 |
| `scripts` | 配置初始化、模拟服务与自动化测试 |

## 验证与贡献

```bash
sh scripts/test-init-env.sh
docker compose --env-file /dev/null -p dice-check --profile test up --build --abort-on-container-exit --exit-code-from test
```

测试使用临时 PostgreSQL 和模拟 QQ、AI 服务。请查看[贡献指南](CONTRIBUTING.md)和[安全反馈](SECURITY.md)。兼容情况参见 [OlivaDiceCore 功能对照](docs/OLIVADICE_COMPATIBILITY.md)和[国内骰娘兼容性说明](docs/DOMESTIC_DICE_COMPATIBILITY.md)。

## 许可

项目使用 [GNU AGPL-3.0-or-later](LICENSE)。QQ、NapCat、PostgreSQL 和其他第三方软件各自遵循其许可。仓库不分发 QQ、NapCat 二进制或商业模组、规则书原文。请只导入和分享有权使用的内容。
