use dice_application::AppError;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha20Rng;
use serde::Serialize;
use serde_json::Value;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
pub struct DeckDraw {
    pub deck_id: Uuid,
    pub deck_name: String,
    pub entry: String,
    pub entry_id: Option<Uuid>,
    pub title: String,
    pub body: String,
    pub image_asset_id: Option<Uuid>,
    pub entry_index: usize,
    pub draw_mode: String,
    pub remaining_count: Option<usize>,
    pub reshuffled: bool,
}

pub async fn draw_deck_entry(
    tx: &mut Transaction<'_, Postgres>,
    deck_id: Uuid,
    campaign_id: Option<Uuid>,
) -> Result<DeckDraw, AppError> {
    let row = sqlx::query(
        "SELECT id,campaign_id,name,entries,draw_mode FROM decks WHERE id=$1 FOR SHARE",
    )
    .bind(deck_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(internal)?
    .ok_or(AppError::NotFound)?;
    let deck_campaign_id: Option<Uuid> = row.try_get("campaign_id").ok();
    if deck_campaign_id.is_some_and(|expected| Some(expected) != campaign_id) {
        return Err(AppError::Validation("牌堆不属于当前跑团".into()));
    }
    let name: String = row.get("name");
    struct Entry {
        id: Option<Uuid>,
        title: String,
        body: String,
        image_asset_id: Option<Uuid>,
    }
    let entry_rows = sqlx::query(
        "SELECT id,title,body,image_asset_id FROM deck_entries WHERE deck_id=$1 \
         ORDER BY position,created_at,id LIMIT 10001",
    )
    .bind(deck_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(internal)?;
    let entries = if entry_rows.is_empty() {
        let raw_entries: Value = row.get("entries");
        raw_entries
            .as_array()
            .ok_or_else(|| AppError::Validation(format!("牌堆「{name}」的数据格式无效")))?
            .iter()
            .map(|entry| {
                let body = entry
                    .as_str()
                    .filter(|value| !value.trim().is_empty() && value.chars().count() <= 2_000)
                    .map(str::to_owned)
                    .ok_or_else(|| AppError::Validation(format!("牌堆「{name}」包含无效牌项")))?;
                Ok(Entry {
                    id: None,
                    title: String::new(),
                    body,
                    image_asset_id: None,
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?
    } else {
        entry_rows
            .into_iter()
            .map(|entry| Entry {
                id: Some(entry.get("id")),
                title: entry.get("title"),
                body: entry.get("body"),
                image_asset_id: entry.try_get("image_asset_id").ok(),
            })
            .collect::<Vec<_>>()
    };
    if entries.is_empty() {
        return Err(AppError::Validation(format!(
            "牌堆「{name}」没有可抽取的牌项"
        )));
    }
    if entries.len() > 10_000 {
        return Err(AppError::Validation(format!(
            "牌堆「{name}」的牌项超过 10000 条"
        )));
    }
    let draw_mode: String = row.get("draw_mode");
    let mut rng = ChaCha20Rng::from_entropy();
    if draw_mode == "with_replacement" {
        let entry_index = rng.gen_range(0..entries.len());
        let selected = &entries[entry_index];
        return Ok(DeckDraw {
            deck_id,
            deck_name: name,
            entry: format_entry(&selected.title, &selected.body),
            entry_id: selected.id,
            title: selected.title.clone(),
            body: selected.body.clone(),
            image_asset_id: selected.image_asset_id,
            entry_index,
            draw_mode,
            remaining_count: None,
            reshuffled: false,
        });
    }
    if draw_mode != "without_replacement" {
        return Err(AppError::Validation(format!(
            "牌堆「{name}」使用了不支持的抽取模式"
        )));
    }
    let campaign_id = campaign_id
        .ok_or_else(|| AppError::Validation("无放回牌堆必须在一个已授权的跑团中抽取".into()))?;
    let initial = (0..entries.len() as i32).collect::<Vec<_>>();
    let inserted = sqlx::query(
        "INSERT INTO deck_draw_states(deck_id,campaign_id,remaining_indices,entry_count) \
         VALUES($1,$2,$3,$4) ON CONFLICT(deck_id,campaign_id) DO NOTHING",
    )
    .bind(deck_id)
    .bind(campaign_id)
    .bind(&initial)
    .bind(entries.len() as i32)
    .execute(&mut **tx)
    .await
    .map_err(internal)?
    .rows_affected()
        == 1;
    let state = sqlx::query(
        "SELECT remaining_indices,entry_count FROM deck_draw_states \
         WHERE deck_id=$1 AND campaign_id=$2 FOR UPDATE",
    )
    .bind(deck_id)
    .bind(campaign_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(internal)?;
    let mut remaining: Vec<i32> = state.get("remaining_indices");
    let previous_count: i32 = state.get("entry_count");
    let reset = previous_count != entries.len() as i32
        || remaining.is_empty()
        || remaining
            .iter()
            .any(|index| *index < 0 || *index as usize >= entries.len());
    if reset {
        remaining = initial;
    }
    let position = rng.gen_range(0..remaining.len());
    let entry_index = remaining.swap_remove(position) as usize;
    sqlx::query(
        "UPDATE deck_draw_states SET remaining_indices=$3,entry_count=$4,revision=revision+1,updated_at=now() \
         WHERE deck_id=$1 AND campaign_id=$2",
    )
    .bind(deck_id)
    .bind(campaign_id)
    .bind(&remaining)
    .bind(entries.len() as i32)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    let selected = &entries[entry_index];
    Ok(DeckDraw {
        deck_id,
        deck_name: name,
        entry: format_entry(&selected.title, &selected.body),
        entry_id: selected.id,
        title: selected.title.clone(),
        body: selected.body.clone(),
        image_asset_id: selected.image_asset_id,
        entry_index,
        draw_mode,
        remaining_count: Some(remaining.len()),
        reshuffled: !inserted && reset,
    })
}

fn format_entry(title: &str, body: &str) -> String {
    match (title.trim(), body.trim()) {
        ("", "") => "抽到一张图片牌".into(),
        ("", body) => body.into(),
        (title, "") => title.into(),
        (title, body) => format!("{title}\n{body}"),
    }
}

fn internal(error: impl std::fmt::Display) -> AppError {
    AppError::Internal(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PgRepository;
    use serde_json::json;

    #[tokio::test]
    async fn without_replacement_draws_every_entry_before_reshuffling() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let mut tx = repository.pool().begin().await.unwrap();
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) VALUES('牌堆测试群',$1,'one_bot11') RETURNING id",
        )
        .bind(format!("deck-test-{}", Uuid::new_v4()))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,'牌堆测试团','active') RETURNING id",
        )
        .bind(group_id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let deck_id: Uuid = sqlx::query_scalar(
            "INSERT INTO decks(campaign_id,name,entries,draw_mode) VALUES($1,'两张牌',$2,'without_replacement') RETURNING id",
        )
        .bind(campaign_id)
        .bind(json!(["甲", "乙"]))
        .fetch_one(&mut *tx)
        .await
        .unwrap();

        let first = draw_deck_entry(&mut tx, deck_id, Some(campaign_id))
            .await
            .unwrap();
        let second = draw_deck_entry(&mut tx, deck_id, Some(campaign_id))
            .await
            .unwrap();
        assert_ne!(first.entry_index, second.entry_index);
        assert_eq!(first.remaining_count, Some(1));
        assert_eq!(second.remaining_count, Some(0));
        assert!(!first.reshuffled);
        assert!(!second.reshuffled);

        let third = draw_deck_entry(&mut tx, deck_id, Some(campaign_id))
            .await
            .unwrap();
        assert!(third.reshuffled);
        assert_eq!(third.remaining_count, Some(1));
        tx.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn structured_entry_keeps_title_body_and_media_identity() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let mut tx = repository.pool().begin().await.unwrap();
        let user_id: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,display_name,password_hash,role) VALUES($1,'牌堆管理员','test','admin') RETURNING id",
        )
        .bind(format!("deck-media-{}", Uuid::new_v4()))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let asset_id: Uuid = sqlx::query_scalar(
            "INSERT INTO media_assets(purpose,content_type,original_name,byte_size,sha256,data,created_by) \
             VALUES('deck_entry','image/png','card.png',8,'test',$1,$2) RETURNING id",
        )
        .bind(vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a])
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let deck_id: Uuid = sqlx::query_scalar(
            "INSERT INTO decks(name,entries,draw_mode) VALUES('富媒体牌堆','[]','with_replacement') RETURNING id",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let entry_id: Uuid = sqlx::query_scalar(
            "INSERT INTO deck_entries(deck_id,title,body,image_asset_id) VALUES($1,'门后的声音','你听见缓慢的脚步声。',$2) RETURNING id",
        )
        .bind(deck_id)
        .bind(asset_id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();

        let draw = draw_deck_entry(&mut tx, deck_id, None).await.unwrap();
        assert_eq!(draw.entry_id, Some(entry_id));
        assert_eq!(draw.title, "门后的声音");
        assert_eq!(draw.body, "你听见缓慢的脚步声。");
        assert_eq!(draw.entry, "门后的声音\n你听见缓慢的脚步声。");
        assert_eq!(draw.image_asset_id, Some(asset_id));
        tx.rollback().await.unwrap();
    }
}
