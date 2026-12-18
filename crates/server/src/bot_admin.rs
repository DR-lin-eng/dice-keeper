use chrono::{DateTime, Utc};
use dice_application::AppError;
use dice_domain::{ExternalIdentity, TransportKind};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::auth;

const SITE_KEY_BYTES: usize = 32;
const SITE_KEY_ENCODED_LEN: usize = 43;

pub(crate) struct IssuedBotAdminKey {
    /// The only copy of the plaintext key. Return it to the site administrator once.
    pub(crate) key: String,
    pub(crate) issued_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BotAdminKeyStatus {
    pub(crate) available: bool,
    pub(crate) issued_at: Option<DateTime<Utc>>,
    pub(crate) grant_count: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BotAdminAuthentication {
    Granted,
    Rejected,
}

#[cfg(test)]
pub(crate) static BOT_ADMIN_AUTH_TEST_LOCK: tokio::sync::Mutex<()> =
    tokio::sync::Mutex::const_new(());

pub(crate) async fn issue_site_key(pool: &PgPool) -> Result<IssuedBotAdminKey, AppError> {
    let key = auth::random_token(SITE_KEY_BYTES);
    debug_assert_eq!(key.len(), SITE_KEY_ENCODED_LEN);
    let key_hash = hash_site_key(&key);
    let issued_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO bot_admin_site_key(singleton,key_hash,rotated_at) \
         VALUES(true,$1,now()) \
         ON CONFLICT(singleton) DO UPDATE SET \
           key_hash = EXCLUDED.key_hash, \
           rotated_at = EXCLUDED.rotated_at \
         RETURNING rotated_at",
    )
    .bind(key_hash)
    .fetch_one(pool)
    .await
    .map_err(internal)?;
    Ok(IssuedBotAdminKey { key, issued_at })
}

pub(crate) async fn site_key_status(pool: &PgPool) -> Result<BotAdminKeyStatus, AppError> {
    let row = sqlx::query(
        "SELECT (SELECT rotated_at FROM bot_admin_site_key WHERE singleton) AS rotated_at, \
                (SELECT count(*) FROM bot_admin_grants) AS grant_count",
    )
    .fetch_one(pool)
    .await
    .map_err(internal)?;
    let issued_at: Option<DateTime<Utc>> = row.get("rotated_at");
    Ok(BotAdminKeyStatus {
        available: issued_at.is_some(),
        issued_at,
        grant_count: row.get("grant_count"),
    })
}

pub(crate) async fn authenticate_and_grant(
    pool: &PgPool,
    identity: &ExternalIdentity,
    candidate: &str,
) -> Result<BotAdminAuthentication, AppError> {
    if !valid_site_key_candidate(candidate) {
        return Ok(BotAdminAuthentication::Rejected);
    }
    let candidate_hash = hash_site_key(candidate);
    let mut transaction = pool.begin().await.map_err(internal)?;
    let consumed: Option<bool> = sqlx::query_scalar(
        "DELETE FROM bot_admin_site_key WHERE singleton AND key_hash=$1 RETURNING singleton",
    )
    .bind(candidate_hash)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(internal)?;
    if consumed != Some(true) {
        transaction.rollback().await.map_err(internal)?;
        return Ok(BotAdminAuthentication::Rejected);
    }

    sqlx::query(
        "INSERT INTO bot_admin_grants \
           (transport_kind,bot_id,external_id,granted_at,last_authenticated_at) \
         VALUES($1,$2,$3,now(),now()) \
         ON CONFLICT(transport_kind,bot_id,external_id) DO UPDATE SET \
           last_authenticated_at=EXCLUDED.last_authenticated_at",
    )
    .bind(transport_text(&identity.transport))
    .bind(&identity.bot_id)
    .bind(&identity.external_id)
    .execute(&mut *transaction)
    .await
    .map_err(internal)?;
    let audit_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO audit_events \
           (id,action,resource_type,after_value,request_id) \
         VALUES($1,'bot_admin.granted','external_identity',$2,$3)",
    )
    .bind(audit_id)
    .bind(json!({
        "transport_kind": transport_text(&identity.transport),
        "bot_id": &identity.bot_id,
        "external_id": &identity.external_id,
        "one_time_key_consumed": true,
    }))
    .bind(format!("bot-admin-auth:{audit_id}"))
    .execute(&mut *transaction)
    .await
    .map_err(internal)?;
    transaction.commit().await.map_err(internal)?;
    Ok(BotAdminAuthentication::Granted)
}

pub(crate) async fn is_bot_admin(
    pool: &PgPool,
    identity: &ExternalIdentity,
) -> Result<bool, AppError> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM bot_admin_grants \
         WHERE transport_kind=$1 AND bot_id=$2 AND external_id=$3)",
    )
    .bind(transport_text(&identity.transport))
    .bind(&identity.bot_id)
    .bind(&identity.external_id)
    .fetch_one(pool)
    .await
    .map_err(internal)
}

fn valid_site_key_candidate(candidate: &str) -> bool {
    candidate.len() == SITE_KEY_ENCODED_LEN
        && candidate
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn hash_site_key(key: &str) -> String {
    format!("{:x}", Sha256::digest(key.as_bytes()))
}

fn transport_text(kind: &TransportKind) -> &'static str {
    match kind {
        TransportKind::QqOfficial => "qq_official",
        TransportKind::OneBot11 => "one_bot11",
        TransportKind::Simulator => "simulator",
    }
}

fn internal(error: impl std::fmt::Display) -> AppError {
    AppError::Internal(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(bot_id: &str, external_id: &str) -> ExternalIdentity {
        ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: bot_id.into(),
            scope_id: String::new(),
            external_id: external_id.into(),
        }
    }

    #[test]
    fn generated_key_shape_is_strict_and_hash_never_contains_plaintext() {
        let key = auth::random_token(SITE_KEY_BYTES);
        assert!(valid_site_key_candidate(&key));
        let hash = hash_site_key(&key);
        assert_eq!(hash.len(), 64);
        assert_ne!(hash, key);
        assert!(!hash.contains(&key));
        for invalid in [
            "",
            "short",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa ",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            assert!(!valid_site_key_candidate(invalid));
        }
    }

    #[tokio::test]
    async fn issued_keys_are_single_use_and_grants_remain_transport_scoped() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let _guard = BOT_ADMIN_AUTH_TEST_LOCK.lock().await;
        let repository = dice_infrastructure::PgRepository::connect(&database_url)
            .await
            .expect("bot admin test repository");
        let pool = repository.pool();
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        let first = identity(&format!("bot-{suffix}"), &format!("user-{suffix}"));
        let second = identity(&first.bot_id, &format!("second-user-{suffix}"));
        let other_bot = identity(&format!("other-{suffix}"), &first.external_id);
        let mut other_transport = first.clone();
        other_transport.transport = TransportKind::QqOfficial;
        let mut other_scope = first.clone();
        other_scope.scope_id = format!("group-{suffix}");
        let previous: Option<(String, DateTime<Utc>)> =
            sqlx::query_as("SELECT key_hash,rotated_at FROM bot_admin_site_key WHERE singleton")
                .fetch_optional(pool)
                .await
                .expect("previous bot admin key");
        let issuance = issue_site_key(pool).await.expect("issue bot admin key");
        assert!(issuance.issued_at <= Utc::now());

        let stored_hash: String =
            sqlx::query_scalar("SELECT key_hash FROM bot_admin_site_key WHERE singleton")
                .fetch_one(pool)
                .await
                .expect("stored key hash");
        assert_eq!(stored_hash, hash_site_key(&issuance.key));
        assert_ne!(stored_hash, issuance.key);
        let mut wrong_key = auth::random_token(SITE_KEY_BYTES);
        while wrong_key == issuance.key {
            wrong_key = auth::random_token(SITE_KEY_BYTES);
        }
        assert_eq!(
            authenticate_and_grant(pool, &first, &wrong_key)
                .await
                .unwrap(),
            BotAdminAuthentication::Rejected
        );
        assert_eq!(
            authenticate_and_grant(pool, &first, &issuance.key)
                .await
                .unwrap(),
            BotAdminAuthentication::Granted
        );
        assert_eq!(
            authenticate_and_grant(pool, &second, &issuance.key)
                .await
                .unwrap(),
            BotAdminAuthentication::Rejected
        );
        assert!(is_bot_admin(pool, &first).await.unwrap());
        assert!(is_bot_admin(pool, &other_scope).await.unwrap());
        assert!(!is_bot_admin(pool, &other_bot).await.unwrap());
        assert!(!is_bot_admin(pool, &other_transport).await.unwrap());
        assert!(!is_bot_admin(pool, &second).await.unwrap());
        let audit: serde_json::Value = sqlx::query_scalar(
            "SELECT after_value FROM audit_events \
             WHERE action='bot_admin.granted' AND after_value->>'bot_id'=$1 \
             AND after_value->>'external_id'=$2 ORDER BY occurred_at DESC LIMIT 1",
        )
        .bind(&first.bot_id)
        .bind(&first.external_id)
        .fetch_one(pool)
        .await
        .expect("bot administrator grant audit");
        assert_eq!(audit["transport_kind"], "one_bot11");
        assert_eq!(audit["one_time_key_consumed"], true);
        assert!(!audit.to_string().contains(&issuance.key));

        let status = site_key_status(pool).await.unwrap();
        assert!(!status.available);
        assert!(status.issued_at.is_none());
        assert!(status.grant_count >= 1);

        let next_issuance = issue_site_key(pool)
            .await
            .expect("issue the next bot admin key");
        assert_ne!(next_issuance.key, issuance.key);
        assert_eq!(
            authenticate_and_grant(pool, &second, &next_issuance.key)
                .await
                .unwrap(),
            BotAdminAuthentication::Granted
        );
        assert!(is_bot_admin(pool, &second).await.unwrap());
        assert_eq!(
            authenticate_and_grant(pool, &other_bot, &next_issuance.key)
                .await
                .unwrap(),
            BotAdminAuthentication::Rejected
        );
        let status = site_key_status(pool).await.unwrap();
        assert!(!status.available);
        assert!(status.issued_at.is_none());
        assert!(status.grant_count >= 2);

        sqlx::query("DELETE FROM bot_admin_grants WHERE bot_id=$1 AND external_id=ANY($2)")
            .bind(&first.bot_id)
            .bind(vec![first.external_id.clone(), second.external_id.clone()])
            .execute(pool)
            .await
            .expect("remove bot admin test grants");
        sqlx::query(
            "DELETE FROM audit_events WHERE action='bot_admin.granted' \
             AND after_value->>'bot_id'=$1 AND after_value->>'external_id'=ANY($2)",
        )
        .bind(&first.bot_id)
        .bind(vec![first.external_id, second.external_id])
        .execute(pool)
        .await
        .expect("remove bot admin test audits");
        if let Some((key_hash, rotated_at)) = previous {
            sqlx::query(
                "INSERT INTO bot_admin_site_key(singleton,key_hash,rotated_at) \
                 VALUES(true,$1,$2) ON CONFLICT(singleton) DO UPDATE SET \
                   key_hash = EXCLUDED.key_hash, \
                   rotated_at = EXCLUDED.rotated_at",
            )
            .bind(key_hash)
            .bind(rotated_at)
            .execute(pool)
            .await
            .expect("restore previous bot admin key");
        } else {
            sqlx::query("DELETE FROM bot_admin_site_key WHERE singleton")
                .execute(pool)
                .await
                .expect("remove bot admin test key");
        }
    }
}
