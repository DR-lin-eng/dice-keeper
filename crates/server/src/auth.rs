use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{Duration, Utc};
use dice_application::{AppError, NewUser, Repository, Session, User, UserRole};
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::state::AppState;

pub const SESSION_COOKIE: &str = "dice_session";
pub const CSRF_COOKIE: &str = "dice_csrf";

pub fn hash_password(password: &str) -> Result<String, AppError> {
    if password.chars().count() < 12 || password.len() > 1_024 {
        return Err(AppError::Validation(
            "password must contain 12 to 1024 characters".into(),
        ));
    }
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .to_string())
}

pub fn validate_account_identity(username: &str, display_name: &str) -> Result<(), AppError> {
    let username = username.trim();
    let username_len = username.chars().count();
    let display_len = display_name.trim().chars().count();
    if !(3..=64).contains(&username_len)
        || !(1..=80).contains(&display_len)
        || !username
            .chars()
            .all(|value| value.is_alphanumeric() || matches!(value, '_' | '-' | '.'))
    {
        return Err(AppError::Validation(
            "invalid username or display name".into(),
        ));
    }
    Ok(())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).ok().is_some_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

pub fn random_token(bytes: usize) -> String {
    let mut value = vec![0; bytes];
    OsRng.fill_bytes(&mut value);
    URL_SAFE_NO_PAD.encode(value)
}

pub fn token_hash(token: &str, secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.update(token.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

pub async fn issue_session(state: &AppState, user: &User) -> Result<(String, String), AppError> {
    let token = random_token(32);
    let csrf = random_token(24);
    state
        .repo
        .create_session(Session {
            id: Uuid::now_v7(),
            user_id: user.id,
            token_hash: token_hash(&token, &state.config.session_secret),
            csrf_token: csrf.clone(),
            expires_at: Utc::now() + Duration::days(14),
        })
        .await?;
    Ok((token, csrf))
}

#[derive(Clone)]
pub struct AuthUser(pub User);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = crate::error::ApiError;
    fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        let cookie = parts
            .headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| cookie_value(v, SESSION_COOKIE))
            .map(str::to_owned);
        let state = state.clone();
        async move {
            let token = cookie.ok_or(crate::error::ApiError(AppError::Unauthenticated))?;
            let user = state
                .repo
                .user_by_session_hash(&token_hash(&token, &state.config.session_secret))
                .await?;
            Ok(AuthUser(user))
        }
    }
}

pub struct Csrf;
impl FromRequestParts<AppState> for Csrf {
    type Rejection = crate::error::ApiError;
    fn from_request_parts(
        parts: &mut Parts,
        _: &AppState,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        let header = parts
            .headers
            .get("x-csrf-token")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let cookie = parts
            .headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| cookie_value(v, CSRF_COOKIE))
            .map(str::to_owned);
        async move {
            if header.is_some() && header == cookie {
                Ok(Csrf)
            } else {
                Err(crate::error::ApiError(AppError::Forbidden))
            }
        }
    }
}

pub fn cookie_value<'a>(cookies: &'a str, name: &str) -> Option<&'a str> {
    cookies
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find_map(|(k, v)| (k == name).then_some(v))
}
pub fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=1209600{}",
        if secure { "; Secure" } else { "" }
    )
}
pub fn csrf_cookie(token: &str, secure: bool) -> String {
    format!(
        "{CSRF_COOKIE}={token}; Path=/; SameSite=Strict; Max-Age=1209600{}",
        if secure { "; Secure" } else { "" }
    )
}
pub fn clear_session_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
}
pub fn clear_csrf_cookie() -> String {
    format!("{CSRF_COOKIE}=; Path=/; SameSite=Strict; Max-Age=0")
}

pub async fn bootstrap_owner(
    state: &AppState,
    username: String,
    display_name: String,
    password: String,
) -> Result<User, AppError> {
    if state.repo.is_bootstrapped().await? {
        return Err(AppError::Conflict("site already bootstrapped".into()));
    }
    validate_account_identity(&username, &display_name)?;
    state
        .repo
        .create_user(NewUser {
            username,
            display_name,
            role: UserRole::Owner,
            password_hash: hash_password(&password)?,
        })
        .await
}
