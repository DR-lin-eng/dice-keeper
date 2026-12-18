# 参与夜骰开发

建议先用演练数据复现问题。提交时写明变更范围、验证命令和未覆盖的平台。敏感问题按[安全反馈](SECURITY.md)处理。

## 开发和验证

构建环境使用 Rust 1.88、Node.js 22 和 PostgreSQL 17。直接运行数据库测试前，确认 `DATABASE_URL` 只指向可丢弃的测试库。推荐从仓库根目录执行完整的隔离测试。

```bash
sh scripts/test-init-env.sh
docker compose --env-file /dev/null -p dice-check --profile test up --build --abort-on-container-exit --exit-code-from test
```

容器运行格式检查、Clippy、Rust 单元与属性测试、迁移、托管配置脚本、前端类型检查与 Vitest、生产构建、模拟通道和浏览器测试。Windows 便携版还需要[原生验收](windows/README.md)。

只改前端时可以快速检查以下几项。

```bash
npm --prefix frontend ci
npm --prefix frontend run typecheck
npm --prefix frontend run test
npm --prefix frontend run build
```

## Docker 镜像构建

CI 的 `runtime` 矩阵在 AMD64 和 ARM64 原生运行器上使用 Docker Buildx 构建 `runtime` 阶段，并用全新配置和数据库启动每个镜像。来自主仓库 `main` 的推送或手动运行才能发布到 GHCR。拉取请求只做验证，没有包写入权限。构建、启动或 Docker 全套测试失败时不会更新 `latest`。只有发布任务获得 `packages: write`，无需配置个人令牌。

运行环境默认拉取预编译镜像。开发调试时可显式构建本机版本并覆盖镜像名，使用独立项目、测试配置及空闲端口，避免连接现有数据卷。

```bash
docker build --target runtime -t dice-keeper:local .
DICE_IMAGE=dice-keeper:local docker compose -p dice-dev --profile runtime up -d --no-build app
```

## 提交前

- 数据库变更请新增顺序迁移，保留已发布 SQL 文件及校验值。
- 修改指令时一起更新 `docs/BOT_COMMANDS.md`，该文件会嵌入服务端和 Windows 便携包。
- 涉及角色权限、暗骰、资料分享、登录流程或 AI 上下文时，请补充拒绝访问与隐私保护测试。
- 用 `git diff --cached --stat`、`git diff --cached --check` 和 `git status --short` 核对文件。仅用虚构账号和测试密钥。遇到真实数据先从提交中移除，并按需撤销凭据。
- 不要提交第三方程序、聊天导出、未授权素材、已运行的便携目录、构建产物和备份。工作台中的人物卡表格必须保持空白。

## 预览和发布站点

```bash
npm --prefix site ci --ignore-scripts
npm --prefix site run build
python3 -m http.server 8081 --bind 127.0.0.1 --directory site/dist
```

浏览器打开 [本机预览](http://127.0.0.1:8081)。`site/build.mjs` 从指定的 Markdown、空白人物卡和静态资源生成站点，检查页面相对链接与搜索锚点。请勿把工作台、用户数据或根目录作为发布目录。

Pages 工作流在拉取请求上只构建验证。合并到 `main` 后，相关文档、模板、人物卡和工作流的变化会发布 `site/dist`。也可在 Actions 的 Pages 工作流中手动触发。部署不需要填写机器人、AI 或数据库凭据。
