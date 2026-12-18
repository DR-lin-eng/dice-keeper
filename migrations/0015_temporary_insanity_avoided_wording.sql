UPDATE reply_templates
SET template_text = '智力鉴定 {expression}={roll}/{target} 【{level}】还好没有出什么事……没事，傻人有傻福也是一种好事。',
    updated_at = now()
WHERE event_kind = 'temporary_insanity'
  AND success_level = 'avoided'
  AND is_default
  AND template_text = '智力鉴定 {expression}={roll}/{target} 【{level}】你没有完全理解眼前的恐怖，暂时逃过了疯狂。';
