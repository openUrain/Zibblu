use crate::{
    ACTIVE_SESSION, App, Auth, Error, Result, accounts::issue_session, chats::lock_message_feed,
    devices::credential_hash,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use uuid::Uuid;
use zibblu_core::{ClientPlatform, QrLoginChallenge, QrLoginIdentity, QrLoginProof, QrLoginRedeem, Session, User};

fn unavailable() -> Error {
    Error(
        StatusCode::NOT_FOUND,
        "This sign-in code is no longer available. Create a new code on your computer.",
    )
}

pub(crate) async fn start(
    State(app): State<App>,
    Json(platform): Json<ClientPlatform>,
) -> Result<Json<QrLoginChallenge>> {
    if platform.is_mobile() {
        return Err(Error::bad("Show a sign-in code on your computer."));
    }
    let key = || format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let challenge = QrLoginChallenge {
        id: Uuid::new_v4(),
        approve_key: key(),
        poll_key: key(),
        expires_in: 120,
    };
    let mut tx = app.db.begin().await?;
    sqlx::query("LOCK TABLE qr_sign_ins IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM qr_sign_ins WHERE expires_at <= clock_timestamp()")
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM qr_sign_ins")
        .fetch_one(&mut *tx)
        .await?;
    if count >= 4096 {
        return Err(Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "QR sign-in is busy. Try again in a moment.",
        ));
    }
    sqlx::query(
        "INSERT INTO qr_sign_ins (id, platform, approve_hash, poll_hash) VALUES ($1,$2,$3,$4)",
    )
    .bind(challenge.id)
    .bind(platform.as_str())
    .bind(credential_hash(&challenge.approve_key)?)
    .bind(credential_hash(&challenge.poll_key)?)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(challenge))
}

pub(crate) async fn approve(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<Uuid>,
    Json(proof): Json<QrLoginProof>,
) -> Result<StatusCode> {
    if !matches!(auth.platform.as_str(), "android" | "ios") {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "Confirm this sign-in on your phone.",
        ));
    }
    let mut tx = app.db.begin().await?;
    lock_message_feed(&mut tx).await?;
    auth.require(&mut tx).await?;
    let changed = sqlx::query("UPDATE qr_sign_ins SET approved_token_hash = $3
        WHERE id = $1 AND approve_hash = $2 AND approved_token_hash IS NULL AND expires_at > clock_timestamp()")
        .bind(id).bind(credential_hash(&proof.key)?).bind(&auth.token_hash).execute(&mut *tx).await?;
    if changed.rows_affected() == 0 {
        return Err(unavailable());
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn status(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(proof): Json<QrLoginProof>,
) -> Result<Json<Option<QrLoginIdentity>>> {
    let approved: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT approved_token_hash FROM qr_sign_ins
        WHERE id = $1 AND poll_hash = $2 AND expires_at > clock_timestamp()",
    )
    .bind(id)
    .bind(credential_hash(&proof.key)?)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(unavailable)?;
    let Some(approved) = approved else {
        return Ok(Json(None));
    };
    let mut connection = app.db.acquire().await?;
    Ok(Json(Some(approved_user(&mut connection, approved).await?)))
}

async fn approved_user(db: &mut sqlx::PgConnection, token_hash: Vec<u8>) -> Result<QrLoginIdentity> {
    let (id, _, _, _): (Uuid, i64, Uuid, String) = sqlx::query_as(ACTIVE_SESSION)
        .bind(token_hash)
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(unavailable)?;
    let (handle, display_name) = sqlx::query_as(
        "SELECT handle, nullif(display_name, '') FROM accounts WHERE id = $1",
    )
    .bind(id)
    .fetch_one(db)
    .await?;
    Ok(QrLoginIdentity { user: User { id, handle }, display_name })
}

pub(crate) async fn redeem(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(proof): Json<QrLoginRedeem>,
) -> Result<Json<Session>> {
    let key = credential_hash(&proof.device_key)?;
    let mut tx = app.db.begin().await?;
    lock_message_feed(&mut tx).await?;
    let (platform, approved): (String, Vec<u8>) = sqlx::query_as("SELECT platform, approved_token_hash FROM qr_sign_ins
        WHERE id = $1 AND poll_hash = $2 AND expires_at > clock_timestamp() AND approved_token_hash IS NOT NULL FOR UPDATE")
        .bind(id).bind(credential_hash(&proof.key)?).fetch_optional(&mut *tx).await?.ok_or_else(unavailable)?;
    let user = approved_user(&mut tx, approved).await?.user;
    let session = issue_session(&mut tx, &app, user, &key, &platform).await?;
    sqlx::query("DELETE FROM qr_sign_ins WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(session))
}
