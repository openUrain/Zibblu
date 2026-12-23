//! Check a native request against the logged-in device's current visibility.
//! Identifiers stay at Zibblu Online. Never pass this request to the Gateway.
use crate::{App, Auth, Error, Result};
use axum::{Json, extract::State, http::StatusCode};
use uuid::Uuid;
use zibblu_core::AiContextCheck;

pub(crate) async fn check(
    State(app): State<App>,
    auth: Auth,
    Json(request): Json<AiContextCheck>,
) -> Result<Json<(Uuid, Uuid)>> {
    if request.chats.len() > 18
        || request.messages.len() > 64
        || request.contacts.len() > 8
        || request.messages.iter().any(|&seq| seq <= 0)
    {
        return Err(Error::bad("Invalid AI context."));
    }
    let (chats, cutoffs): (Vec<_>, Vec<_>) = request.chats.into_iter().unzip();
    let mut db = app.db.acquire().await?;
    let visible: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (
            SELECT 1 FROM unnest($2::uuid[], $3::bigint[]) AS target(id, cutoff)
            WHERE NOT EXISTS (
                SELECT 1 FROM members m WHERE m.account_id=$1 AND m.conversation_id=target.id
                    AND m.active AND m.joined_after=target.cutoff
            )
        ) AND NOT EXISTS (
            SELECT 1 FROM unnest($4::bigint[]) AS source(seq)
            WHERE NOT EXISTS (
                SELECT 1 FROM m1_visible_messages v WHERE v.account_id=$1 AND v.seq=source.seq
                    AND v.conversation_id=ANY($2) AND v.recall_seq IS NULL
            )
        ) AND NOT EXISTS (
            SELECT 1 FROM unnest($5::uuid[]) AS person(id)
            WHERE NOT EXISTS (
                SELECT 1 FROM contacts c JOIN accounts a ON a.id=c.contact_id
                WHERE c.owner_id=$1 AND c.contact_id=person.id AND a.revoked_at IS NULL
            )
        )",
    )
    .bind(auth.user_id)
    .bind(chats)
    .bind(cutoffs)
    .bind(request.messages)
    .bind(request.contacts)
    .fetch_one(&mut *db)
    .await?;
    auth.require(&mut db).await?;
    if !visible {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "AI context is no longer available.",
        ));
    }
    Ok(Json((auth.user_id, auth.device_id)))
}
