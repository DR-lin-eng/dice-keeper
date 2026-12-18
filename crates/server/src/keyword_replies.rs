use rand::{CryptoRng, Rng};
use sqlx::{PgPool, Row};
use uuid::Uuid;

const MAX_KEYWORD_CHARACTERS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeywordReply {
    pub(crate) content: String,
    pub(crate) image_asset_id: Option<Uuid>,
}

/// Looks up an enabled reply for an exact, trimmed group message.
///
/// The group join deliberately makes unsynchronized and bot-disabled groups
/// indistinguishable from keywords that do not exist.
pub(crate) async fn find_exact_keyword_reply(
    pool: &PgPool,
    transport_kind: &str,
    group_external_id: &str,
    content: &str,
) -> Result<Option<KeywordReply>, sqlx::Error> {
    let Some(keyword) = normalized_exact_keyword(content) else {
        return Ok(None);
    };
    let candidates = sqlx::query(
        "SELECT candidate.reply_text,candidate.image_asset_id \
         FROM groups group_record \
         CROSS JOIN reply_profiles default_profile \
         LEFT JOIN campaigns active_campaign \
           ON active_campaign.group_id=group_record.id AND active_campaign.status='active' \
         CROSS JOIN keyword_reply_sets reply_set \
         JOIN keyword_reply_candidates candidate \
           ON candidate.keyword_reply_set_id=reply_set.id \
         WHERE group_record.transport_kind=$1 \
           AND group_record.external_id=$2 \
           AND default_profile.is_default \
           AND group_record.bot_enabled \
           AND (reply_set.reply_profile_id=COALESCE(active_campaign.reply_profile_id,group_record.reply_profile_id,default_profile.id) \
                OR (reply_set.reply_profile_id IS NULL \
                    AND COALESCE(active_campaign.reply_profile_id,group_record.reply_profile_id,default_profile.id)=default_profile.id)) \
           AND reply_set.enabled \
           AND reply_set.keyword=$3 \
           AND candidate.enabled \
         ORDER BY candidate.position,candidate.created_at,candidate.id",
    )
    .bind(transport_kind)
    .bind(group_external_id)
    .bind(keyword)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| KeywordReply {
        content: row.get("reply_text"),
        image_asset_id: row.get("image_asset_id"),
    })
    .collect::<Vec<_>>();

    Ok(choose_random_reply(&candidates, &mut rand::rngs::OsRng).cloned())
}

fn normalized_exact_keyword(content: &str) -> Option<&str> {
    let content = content.trim();
    (!content.is_empty() && content.chars().count() <= MAX_KEYWORD_CHARACTERS).then_some(content)
}

fn choose_random_reply<'a, R>(
    candidates: &'a [KeywordReply],
    rng: &mut R,
) -> Option<&'a KeywordReply>
where
    R: Rng + CryptoRng,
{
    (!candidates.is_empty()).then(|| &candidates[rng.gen_range(0..candidates.len())])
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;
    use rand_chacha::ChaCha20Rng;

    use super::*;

    #[test]
    fn normalization_only_removes_outer_whitespace() {
        assert_eq!(normalized_exact_keyword("  雾灯小姐\n"), Some("雾灯小姐"));
        assert_eq!(
            normalized_exact_keyword("雾灯小姐23134"),
            Some("雾灯小姐23134")
        );
        assert_eq!(normalized_exact_keyword("雾灯 小姐"), Some("雾灯 小姐"));
        assert_eq!(normalized_exact_keyword(" \t\n "), None);
    }

    #[test]
    fn seeded_selection_only_uses_available_candidates() {
        let candidates = [
            KeywordReply {
                content: "我在".into(),
                image_asset_id: None,
            },
            KeywordReply {
                content: "请说".into(),
                image_asset_id: Some(Uuid::nil()),
            },
        ];
        let mut rng = ChaCha20Rng::seed_from_u64(42);
        for _ in 0..20 {
            assert!(candidates.contains(choose_random_reply(&candidates, &mut rng).unwrap()));
        }
        assert!(choose_random_reply(&[], &mut rng).is_none());
    }

    #[tokio::test]
    async fn database_lookup_is_exact_random_and_group_gated() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let pool = PgPool::connect(&database_url).await.unwrap();
        sqlx::migrate!("../../migrations").run(&pool).await.unwrap();

        let suffix = Uuid::new_v4().simple().to_string();
        let group_external_id = format!("keyword-group-{suffix}");
        let keyword = format!("雾灯小姐-{suffix}");
        let user_id: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,display_name,password_hash,role) \
             VALUES($1,'关键词测试管理员','unused','admin') RETURNING id",
        )
        .bind(format!("keyword-admin-{suffix}"))
        .fetch_one(&pool)
        .await
        .unwrap();
        let asset_id: Uuid = sqlx::query_scalar(
            "INSERT INTO media_assets( \
               purpose,content_type,original_name,byte_size,sha256,data,created_by \
             ) VALUES('keyword_reply','image/png','reply.png',4,$1,$2,$3) RETURNING id",
        )
        .bind(format!("keyword-image-{suffix}"))
        .bind(vec![137_u8, 80, 78, 71])
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,bot_enabled) \
             VALUES($1,$2,'one_bot11',true) RETURNING id",
        )
        .bind(format!("关键词测试群-{suffix}"))
        .bind(&group_external_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let set_id: Uuid =
            sqlx::query_scalar("INSERT INTO keyword_reply_sets(keyword) VALUES($1) RETURNING id")
                .bind(&keyword)
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO keyword_reply_candidates( \
               keyword_reply_set_id,reply_text,image_asset_id,position \
             ) VALUES($1,'我在',$2,0),($1,'请说',$2,1)",
        )
        .bind(set_id)
        .bind(asset_id)
        .execute(&pool)
        .await
        .unwrap();

        let selected = find_exact_keyword_reply(
            &pool,
            "one_bot11",
            &group_external_id,
            &format!("  {keyword}  "),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(selected.content.as_str(), "我在" | "请说"));
        assert_eq!(selected.image_asset_id, Some(asset_id));
        assert!(find_exact_keyword_reply(
            &pool,
            "one_bot11",
            &group_external_id,
            &format!("{keyword}23134"),
        )
        .await
        .unwrap()
        .is_none());
        assert!(
            find_exact_keyword_reply(&pool, "qq_official", &group_external_id, &keyword)
                .await
                .unwrap()
                .is_none()
        );

        sqlx::query("UPDATE groups SET bot_enabled=false WHERE id=$1")
            .bind(group_id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            find_exact_keyword_reply(&pool, "one_bot11", &group_external_id, &keyword)
                .await
                .unwrap()
                .is_none()
        );

        sqlx::query("DELETE FROM keyword_reply_sets WHERE id=$1")
            .bind(set_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM media_assets WHERE id=$1")
            .bind(asset_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM users WHERE id=$1")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
    }
}
