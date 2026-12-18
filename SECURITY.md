# 安全反馈与数据保护

发现涉及越权、隐私或凭据的问题，请使用 [GitHub 私密安全报告](https://github.com/DR-lin-eng/dice-keeper/security/advisories/new)。若入口不可用，请先在 Issues 请求维护者开启私密渠道，不要公开复现细节或真实数据。

请注明版本或提交号、部署方式、所需角色、影响和基于虚构数据的最小复现。请勿上传真实的登录二维码、授权 Key、邀请链接、QQ 号、OpenID、Cookie、密钥、数据库备份、群聊、原始日志或已运行过的 Windows 便携目录。

- 首次部署先在回环地址创建所有者。为外部访问配置 HTTPS 与正确的 `DICE_PUBLIC_URL`。
- 生产环境保留 `DICE_REQUIRE_SECURE_SECRETS=true`。数据库与主密钥配套备份，限制接触范围。不要公开 `docker compose config` 的完整输出。
- 如果怀疑凭据已泄露，先限制访问，在对应服务撤销或轮换泄露凭据，核查审计和备份。更换主密钥前应安排解密与重新加密，直接丢弃旧值会导致已有凭据不可读。
- 分享包可能包含用户自己写入的隐私信息。发布前逐项复查文本和图片。提交问题时可使用 `example.test` 与虚构编号。
