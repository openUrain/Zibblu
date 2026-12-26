use crate::{App, Auth, Error, Result};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
use sqlx::FromRow;
use std::io::Cursor;
use uuid::Uuid;
use zibblu_core::{ContactNotes, Profile, ProfileBio, ProfileImage, ProfileRelation, User};

#[derive(FromRow)]
struct ProfileRow {
    handle: String,
    next_handle_change_at: Option<i64>,
    display_name: Option<String>,
    bio: Option<String>,
    avatar: Option<Uuid>,
    cover: Option<Uuid>,
    remark: Option<String>,
    contact_info: Option<String>,
    requester: Option<Uuid>,
}

pub(crate) async fn profile(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<Uuid>,
) -> Result<Json<Profile>> {
    load_profile(&app.db, auth.user_id, id).await
}

async fn load_profile<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Postgres>,
    viewer: Uuid,
    id: Uuid,
) -> Result<Json<Profile>> {
    let row: ProfileRow = sqlx::query_as(
        "SELECT a.handle, nullif(a.display_name, '') AS display_name, c.remark, c.contact_info, r.requester_id AS requester,
                CASE WHEN a.id = $1 AND a.public_id_changed_at > now() - interval '168 hours'
                     THEN ceil(extract(epoch FROM (a.public_id_changed_at + interval '168 hours')) * 1000)::bigint
                END AS next_handle_change_at,
                CASE WHEN a.id = $1 OR c.owner_id IS NOT NULL THEN a.bio END AS bio,
                avatar.version AS avatar, cover.version AS cover
         FROM accounts a
         LEFT JOIN contacts c ON c.owner_id = $1 AND c.contact_id = a.id
         LEFT JOIN contact_requests r ON (r.requester_id = $1 AND r.recipient_id = a.id)
                                      OR (r.recipient_id = $1 AND r.requester_id = a.id)
         LEFT JOIN profile_images avatar ON avatar.account_id = a.id AND avatar.kind = 'avatar'
         LEFT JOIN profile_images cover ON cover.account_id = a.id AND cover.kind = 'cover'
                                      AND (a.id = $1 OR c.owner_id IS NOT NULL)
         WHERE a.id = $2 AND a.revoked_at IS NULL",
    )
    .bind(viewer)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(Error::missing)?;
    let relation = if id == viewer {
        ProfileRelation::Own
    } else if row.remark.is_some() {
        ProfileRelation::Contact
    } else if row.requester == Some(viewer) {
        ProfileRelation::Outgoing
    } else if row.requester.is_some() {
        ProfileRelation::Incoming
    } else {
        ProfileRelation::Stranger
    };
    Ok(Json(Profile {
        display_name: row.display_name,
        next_handle_change_at: row.next_handle_change_at,
        user: User {
            id,
            handle: row.handle,
        },
        relation,
        avatar: row.avatar,
        cover: row.cover,
        bio: row.bio,
        notes: row
            .remark
            .zip(row.contact_info)
            .map(|(remark, contact_info)| ContactNotes {
                remark,
                contact_info,
            }),
    }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HandleEdit {
    expected: String,
    handle: String,
}

pub(crate) async fn set_handle(
    State(app): State<App>,
    auth: Auth,
    Json(input): Json<HandleEdit>,
) -> Result<Json<Profile>> {
    let handle = input.handle.trim();
    let normalized = handle.to_ascii_lowercase();
    if !zibblu_core::valid_handle(handle)
        || matches!(normalized.as_str(), "openurain" | "zibblu" | "admin" | "system")
    {
        return Err(Error::bad("Choose a valid public ID."));
    }
    let mut tx = app.db.begin().await?;
    // Same lock order as enrollment. Recheck the session and compare against
    // the value actually edited, so a stale dialog cannot overwrite a change.
    crate::chats::lock_message_feed(&mut tx).await?;
    auth.require(&mut tx).await?;
    let old: String = sqlx::query_scalar(
        "SELECT handle FROM accounts WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
    )
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::unauthorized)?;
    if old != input.expected {
        return Err(Error::conflict("Public ID changed. Reopen your profile and try again."));
    }
    if old != handle {
        // Changing the one indexed value releases the old ID at commit. Never
        // keep a login or recovery alias that could point at a different user.
        let result = sqlx::query(
            "UPDATE accounts SET handle = $2, public_id_changed_at = clock_timestamp()
             WHERE id = $1 AND (public_id_changed_at IS NULL
                     OR public_id_changed_at <= clock_timestamp() - interval '168 hours')",
        )
        .bind(auth.user_id)
        .bind(handle)
        .execute(&mut *tx)
        .await;
        match result {
            Ok(rows) if rows.rows_affected() == 1 => {}
            Ok(_) => return Err(Error(
                StatusCode::TOO_MANY_REQUESTS,
                "You can change your public ID once every 7 days.",
            )),
            Err(err) if err.as_database_error().is_some_and(|e| e.is_unique_violation()) => {
                return Err(Error::conflict("That username is already in use."));
            }
            Err(err) => return Err(err.into()),
        }
    }
    // The editor needs the committed ID and its server-issued deadline in
    // one response, even if the owner starts another profile edit immediately.
    let profile = load_profile(&mut *tx, auth.user_id, auth.user_id).await?;
    tx.commit().await?;
    Ok(profile)
}

pub(crate) async fn set_name(
    State(app): State<App>,
    auth: Auth,
    Json(name): Json<String>,
) -> Result<StatusCode> {
    let name = name.trim();
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(Error::bad("Enter a display name of up to 64 characters."));
    }
    sqlx::query("UPDATE accounts SET display_name = $2 WHERE id = $1")
        .bind(auth.user_id)
        .bind(name)
        .execute(&app.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn set_bio(
    State(app): State<App>,
    auth: Auth,
    Json(input): Json<ProfileBio>,
) -> Result<StatusCode> {
    let bio = input.bio.trim();
    if bio.chars().count() > 300 || bio.contains('\0') {
        return Err(Error::bad("Enter a bio of up to 300 characters."));
    }
    sqlx::query("UPDATE accounts SET bio = $2 WHERE id = $1")
        .bind(auth.user_id)
        .bind(bio)
        .execute(&app.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn set_notes(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<Uuid>,
    Json(input): Json<ContactNotes>,
) -> Result<StatusCode> {
    let remark = input.remark.trim();
    let info = input.contact_info.trim();
    if remark.chars().count() > 64
        || remark.chars().any(char::is_control)
        || info.chars().count() > 300
        || info.contains('\0')
    {
        return Err(Error::bad(
            "Use up to 64 characters for the remark and 300 for contact details.",
        ));
    }
    let updated = sqlx::query("UPDATE contacts SET remark = $3, contact_info = $4 WHERE owner_id = $1 AND contact_id = $2")
        .bind(auth.user_id).bind(id).bind(remark).bind(info).execute(&app.db).await?;
    if updated.rows_affected() == 0 {
        return Err(Error::missing());
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn image(
    State(app): State<App>,
    auth: Auth,
    Path((id, version)): Path<(Uuid, Uuid)>,
) -> Result<impl IntoResponse> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT data FROM profile_images JOIN accounts ON accounts.id = account_id
         WHERE account_id = $2 AND version = $3 AND accounts.revoked_at IS NULL
           AND (kind = 'avatar' OR account_id = $1 OR EXISTS (
               SELECT 1 FROM contacts WHERE owner_id = $1 AND contact_id = $2
           ))",
    )
    .bind(auth.user_id)
    .bind(id)
    .bind(version)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(Error::missing)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    ))
}

pub(crate) async fn set_image(
    State(app): State<App>,
    auth: Auth,
    Path(kind): Path<ProfileImage>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Uuid>> {
    if headers
        .get(header::CONTENT_TYPE)
        .is_none_or(|value| value != "image/png")
        || !valid_png(&bytes)
    {
        return Err(Error::bad(
            "Choose a PNG image up to 2 MiB and 1024 × 1024 pixels.",
        ));
    }
    let version = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO profile_images (account_id, kind, version, data) VALUES ($1,$2,$3,$4)
         ON CONFLICT (account_id, kind) DO UPDATE SET version = excluded.version, data = excluded.data",
    )
    .bind(auth.user_id).bind(kind.as_str()).bind(version).bind(&bytes[..])
    .execute(&app.db).await?;
    Ok(Json(version))
}

fn valid_png(bytes: &[u8]) -> bool {
    let decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: 8 * 1024 * 1024,
        },
    );
    let Ok(mut reader) = decoder.read_info() else {
        return false;
    };
    let info = reader.info();
    if !(1..=1024).contains(&info.width)
        || !(1..=1024).contains(&info.height)
        || info.animation_control.is_some()
        || info.bit_depth == png::BitDepth::Sixteen
    {
        return false;
    }
    reader.output_buffer_size().is_some_and(|size| {
        reader.next_frame(&mut vec![0; size]).is_ok() && reader.finish().is_ok()
    })
}
