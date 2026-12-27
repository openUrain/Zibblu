use super::*;
use sqlx::SqliteConnection;

const CHANGED: &str = "AI data access changed. Ask again.";

/// Only ordinary data already visible to this profile is eligible. No
/// deserializable grant exists for LAN private history or the filesystem.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AiData {
    Messages,
    Contacts,
    Groups,
    Attachments,
}

/// The renderer can display these flags but cannot supply an access snapshot.
/// The revision changes on each session open and policy edit, even after undo.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct AiAccess {
    /// The first value is scoped to the current Client. The second is the
    /// persisted policy version. A normal restart never rewrites the policy.
    pub revision: [Uuid; 2],
    pub messages: bool,
    pub contacts: bool,
    pub groups: bool,
    pub attachments: bool,
}

impl AiAccess {
    pub fn allows(&self, data: AiData) -> bool {
        match data {
            AiData::Messages => self.messages,
            AiData::Contacts => self.contacts,
            AiData::Groups => self.groups,
            AiData::Attachments => self.attachments,
        }
    }

    pub fn require(&self, data: AiData) -> Result<()> {
        ensure!(
            self.allows(data),
            "AI access to this data is off. Review AI data access in Settings."
        );
        Ok(())
    }

    pub fn can_search(&self) -> bool {
        self.messages || self.attachments
    }
}

/// The profile path already partitions by canonical service and user. A device
/// re-registration invalidates live work and retains all local denials.
pub(super) async fn initialize(db: &mut SqliteConnection, session: &DeviceSession) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ai_data_access (
            id INTEGER PRIMARY KEY CHECK(id=1), owner TEXT NOT NULL, device TEXT NOT NULL,
            revision TEXT NOT NULL,
            messages INTEGER NOT NULL DEFAULT 1 CHECK(messages IN (0,1)),
            contacts INTEGER NOT NULL DEFAULT 1 CHECK(contacts IN (0,1)),
            groups_enabled INTEGER NOT NULL DEFAULT 1 CHECK(groups_enabled IN (0,1)),
            attachments INTEGER NOT NULL DEFAULT 1 CHECK(attachments IN (0,1))
        )",
    )
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "INSERT INTO ai_data_access(id, owner, device, revision) VALUES(1, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET device=excluded.device, revision=excluded.revision
         WHERE owner=excluded.owner AND device<>excluded.device",
    )
    .bind(session.user.id.to_string())
    .bind(session.device_id.to_string())
    .bind(Uuid::new_v4().to_string())
    .execute(db)
    .await?;
    Ok(())
}

/// A task may consult exact attached chats or an object named by the user.
/// There is deliberately no listing or "all history" variant.
#[derive(Clone, Copy)]
pub enum AiDirectoryScope<'a> {
    Attached(&'a [Uuid]),
    /// A display-name match also returns the matched public contact for
    /// subsequent relationship checks. No remarks or roster names.
    NamedChat(&'a str),
    Contact(&'a str),
    Group(&'a str),
}

#[derive(Default, PartialEq, Eq)]
struct DirectoryCandidates {
    chats: Vec<Uuid>,
    contacts: Vec<Uuid>,
}

impl Client {
    async fn ai_directory_candidates(
        &self,
        tx: &mut SqliteConnection,
        expected: &AiAccess,
        scope: AiDirectoryScope<'_>,
    ) -> Result<DirectoryCandidates> {
        ensure!(self.ai_access_in_tx(tx).await? == *expected, CHANGED);
        let (ids, name, groups_only) = match scope {
            AiDirectoryScope::Contact(name) => {
                expected.require(AiData::Contacts)?;
                let ids: Vec<String> = sqlx::query_scalar(
                    "SELECT json_extract(contact.value,'$.id') FROM directory d,
                        json_each(d.payload,'$.contacts') AS contact
                     LEFT JOIN json_each(d.payload,'$.names') AS display
                        ON display.key=json_extract(contact.value,'$.id')
                     WHERE d.id=1 AND (lower(json_extract(contact.value,'$.handle'))=lower(?1)
                        OR lower(display.value)=lower(?1)) ORDER BY 1 LIMIT 2",
                )
                .bind(name)
                .fetch_all(tx)
                .await?;
                return Ok(DirectoryCandidates {
                    chats: Vec::new(),
                    contacts: ids.into_iter().map(|id| Uuid::parse_str(&id)).collect::<Result<_, _>>()?,
                });
            }
            AiDirectoryScope::Group(name) => {
                expected.require(AiData::Groups)?;
                (Vec::new(), Some(name), true)
            }
            AiDirectoryScope::NamedChat(name) => {
                ensure!(AiSearch::valid_chat_name(name), "Invalid chat name.");
                (Vec::new(), Some(name), false)
            }
            AiDirectoryScope::Attached(ids) => (ids.to_vec(), None, false),
        };
        if !groups_only {
            ensure!(
                expected.can_search(),
                "AI access to this data is off. Review AI data access in Settings."
            );
        }
        // A direct peer may also have a public display name. Only current
        // contacts qualify for that lookup. Keep their IDs for Online, as
        // membership alone doesn't verify the contact relationship.
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "WITH named_contacts AS (
                SELECT display.key FROM directory d, json_each(d.payload,'$.names') display
                WHERE d.id=1 AND ?4 AND NOT ?6 AND lower(display.value)=lower(?5)
                  AND EXISTS (SELECT 1 FROM json_each(d.payload,'$.contacts') c
                              WHERE json_extract(c.value,'$.id')=display.key)
             )
             SELECT json_extract(chat.value,'$.id'),
                    CASE WHEN lower(json_extract(p.value,'$.handle'))<>lower(?5)
                         THEN json_extract(p.value,'$.id') END
             FROM directory d, json_each(d.payload,'$.conversations') chat
             LEFT JOIN json_each(chat.value,'$.members') p
                    ON ?4 AND NOT ?6 AND ?5 IS NOT NULL AND json_extract(chat.value,'$.title') IS NULL
                       AND json_extract(p.value,'$.id')<>?1
             WHERE d.id=1 AND EXISTS (SELECT 1 FROM json_each(chat.value,'$.members') own
                    WHERE json_extract(own.value,'$.id')=?1)
               AND NOT EXISTS (SELECT 1 FROM local_deleted_chats
                    WHERE conversation_id=json_extract(chat.value,'$.id'))
               AND (json_extract(chat.value,'$.id') IN (SELECT value FROM json_each(?2))
                  OR (?3 AND lower(json_extract(chat.value,'$.title'))=lower(?5))
                  OR lower(json_extract(p.value,'$.handle'))=lower(?5)
                  OR json_extract(p.value,'$.id') IN (SELECT key FROM named_contacts))
             ORDER BY 1 LIMIT ?7"
        ).bind(self.user.id.to_string()).bind(serde_json::to_string(&ids)?)
            .bind(expected.groups).bind(expected.contacts).bind(name).bind(groups_only)
            .bind(if matches!(scope, AiDirectoryScope::NamedChat(_)) { 2 } else { 9 })
            .fetch_all(tx).await?;
        let mut result = DirectoryCandidates::default();
        for (chat, contact) in rows {
            result.chats.push(Uuid::parse_str(&chat)?);
            if let Some(contact) = contact {
                result.contacts.push(Uuid::parse_str(&contact)?);
            }
        }
        Ok(result)
    }

    pub async fn ai_directory(
        &self,
        expected: &AiAccess,
        scope: AiDirectoryScope<'_>,
    ) -> Result<Directory> {
        // Resolve only IDs first. Stale local contact links and memberships
        // must not let a tool read names or group details before Online agrees.
        let mut tx = self.db.begin().await?;
        let ids = self
            .ai_directory_candidates(&mut tx, expected, scope)
            .await?;
        tx.commit().await?;
        let mut result = Directory::default();
        if ids.chats.is_empty() && ids.contacts.is_empty() {
            return Ok(result);
        }
        self.check_ai_context(expected, &ids.chats, &[], &ids.contacts).await?;

        let mut tx = self.db.begin().await?;
        ensure!(
            self.ai_directory_candidates(&mut tx, expected, scope)
                .await?
                == ids,
            CHANGED
        );
        if matches!(scope, AiDirectoryScope::Contact(_)) {
            let verified = serde_json::to_string(&ids.contacts)?;
            let rows: Vec<(String, Option<String>)> = sqlx::query_as(
                "SELECT contact.value, display.value FROM directory d,
                    json_each(d.payload,'$.contacts') AS contact
                 LEFT JOIN json_each(d.payload,'$.names') AS display
                    ON display.key=json_extract(contact.value,'$.id')
                 WHERE d.id=1 AND json_extract(contact.value,'$.id') IN (SELECT value FROM json_each(?1))",
            ).bind(&verified).fetch_all(&mut *tx).await?;
            for (person, display) in rows {
                let user: User = serde_json::from_str(&person)?;
                if let Some(display) = display {
                    result.names.insert(user.id, display);
                }
                result.contacts.push(user);
            }
        } else {
            let verified = serde_json::to_string(&ids.chats)?;
            // Directory remarks, invitations, previews and avatars are not AI
            // data. A group roster is never exposed to the model.
            let rows: Vec<String> = sqlx::query_scalar(
                "SELECT json_object('id',json_extract(chat.value,'$.id'),
                         'title', CASE WHEN json_extract(chat.value,'$.title') IS NULL THEN NULL
                            WHEN ?2 THEN json_extract(chat.value,'$.title') ELSE 'Group' END,
                         'members',json((SELECT json_group_array(json_object(
                             'id', json_extract(m.value,'$.id'),
                             'handle', CASE WHEN ?3 AND json_extract(chat.value,'$.title') IS NULL
                                THEN json_extract(m.value,'$.handle') ELSE '' END))
                             FROM json_each(chat.value,'$.members') m)),
                         'activity_at', 0, 'preview', NULL)
                 FROM directory d, json_each(d.payload,'$.conversations') chat
                 WHERE d.id=1 AND json_extract(chat.value,'$.id') IN (SELECT value FROM json_each(?1))"
            ).bind(&verified).bind(expected.groups).bind(expected.contacts)
                .fetch_all(&mut *tx).await?;
            for row in rows {
                result.conversations.push(serde_json::from_str(&row)?);
            }
            for id in ids.contacts {
                let peer = result.conversations.iter().flat_map(|chat| &chat.members)
                    .find(|member| member.id == id).context(CHANGED)?;
                result.contacts.push(peer.clone());
            }
        }
        tx.commit().await?;
        self.check_ai_access(expected).await?;
        Ok(result)
    }

    pub(super) async fn ai_access_in_tx(&self, db: &mut SqliteConnection) -> Result<AiAccess> {
        self.ensure_open()?;
        let (revision, messages, contacts, groups, attachments): (String, i64, i64, i64, i64) =
            sqlx::query_as(
                "SELECT revision, messages, contacts, groups_enabled, attachments
                FROM ai_data_access WHERE id=1 AND owner=? AND device=?",
            )
            .bind(self.user.id.to_string())
            .bind(self.device_id.to_string())
            .fetch_optional(db)
            .await?
            .context(CHANGED)?;
        Ok(AiAccess {
            revision: [
                self.ai_session,
                Uuid::parse_str(&revision).context(CHANGED)?,
            ],
            messages: messages == 1,
            contacts: contacts == 1,
            groups: groups == 1,
            attachments: attachments == 1,
        })
    }

    pub async fn ai_access(&self) -> Result<AiAccess> {
        self.ensure_open()?;
        self.ai_access_in_tx(&mut *self.db.acquire().await?).await
    }

    pub async fn change_ai_access(
        &self,
        revision: [Uuid; 2],
        data: AiData,
        allow: bool,
    ) -> Result<AiAccess> {
        self.ensure_open()?;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let current = self.ai_access_in_tx(&mut tx).await?;
        ensure!(current.revision == revision, CHANGED);
        if current.allows(data) != allow {
            let column = match data {
                AiData::Messages => "messages",
                AiData::Contacts => "contacts",
                AiData::Groups => "groups_enabled",
                AiData::Attachments => "attachments",
            };
            sqlx::query(&format!(
                "UPDATE ai_data_access SET {column}=?, revision=? WHERE id=1"
            ))
            .bind(allow)
            .bind(Uuid::new_v4().to_string())
            .execute(&mut *tx)
            .await?;
        }
        let next = self.ai_access_in_tx(&mut tx).await?;
        tx.commit().await?;
        Ok(next)
    }

    pub async fn check_ai_access(&self, expected: &AiAccess) -> Result<()> {
        ensure!(self.ai_access().await? == *expected, CHANGED);
        Ok(())
    }

    /// Ask the owning Zibblu service, never the model provider. No chat text,
    /// attachment metadata, names, search query or local grant leaves this call.
    pub async fn check_ai_context(
        &self,
        expected: &AiAccess,
        chats: &[Uuid],
        messages: &[i64],
        contacts: &[Uuid],
    ) -> Result<()> {
        self.ensure_open()?;
        if !contacts.is_empty() {
            expected.require(AiData::Contacts)?;
        }
        let mut tx = self.db.begin().await?;
        ensure!(self.ai_access_in_tx(&mut tx).await? == *expected, CHANGED);
        let mut targets = Vec::new();
        for &id in chats {
            if targets.iter().any(|&(chat, _)| chat == id) {
                continue;
            }
            let boundary = super::ai_context::ensure_normal_chat(&mut tx, self.user.id, id).await?;
            targets.push((
                id,
                boundary.context("Sync this conversation before using AI.")?,
            ));
        }
        tx.commit().await?;
        let check = AiContextCheck {
            chats: targets,
            messages: messages.to_vec(),
            contacts: contacts.to_vec(),
        };
        let (account, device): (Uuid, Uuid) = self
            .api
            .json(
                self.api
                    .request(Method::POST, "/v2/ai/check-access")
                    .json(&check),
            )
            .await?;
        ensure!(
            account == self.user.id && device == self.device_id,
            "The sign-in state changed."
        );
        self.check_ai_access(expected).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn open(root: &Path, id: Uuid, device_id: Uuid) -> Result<Arc<Client>> {
        Client::open(
            root,
            Api::new("http://127.0.0.1:1")?,
            DeviceSession {
                user: User {
                    id,
                    handle: "synthetic".into(),
                },
                device_id,
                cursor: Uuid::new_v4(),
            },
            false,
        )
        .await
    }

    #[tokio::test]
    async fn named_chat_uses_exact_public_names_and_keeps_ambiguous_candidates_separate() -> Result<()> {
        let root = tempfile::tempdir()?;
        let own = Uuid::new_v4();
        let peer = Uuid::new_v4();
        let chat = Uuid::new_v4();
        let group = Uuid::new_v4();
        let client = open(root.path(), own, Uuid::new_v4()).await?;
        let directory = serde_json::json!({
            "contacts": [{"id": peer, "handle": "laptop_1"}],
            "names": {peer.to_string(): "Dell", own.to_string(): "My name"},
            "remarks": {peer.to_string(): "Secret"},
            "conversations": [
                {"id": chat, "title": null, "joined_after": 0,
                    "members": [{"id": own, "handle": "owner"}, {"id": peer, "handle": "laptop_1"}]},
                {"id": group, "title": "Report", "joined_after": 0,
                    "members": [{"id": own}, {"id": peer}]}
            ]
        });
        sqlx::query("INSERT OR REPLACE INTO directory(id,payload) VALUES (1,?)")
            .bind(directory.to_string()).execute(&client.db).await?;
        let access = client.ai_access().await?;
        let mut tx = client.db.begin().await?;
        let named = AiDirectoryScope::NamedChat;
        let exact = client.ai_directory_candidates(&mut tx, &access, named("dell")).await?;
        assert_eq!(exact.chats, [chat]);
        assert_eq!(exact.contacts, [peer]);
        let handle = client.ai_directory_candidates(&mut tx, &access, named("LAPTOP_1")).await?;
        assert_eq!(handle.chats, [chat]);
        assert!(handle.contacts.is_empty());
        for name in ["Secret", "Del", "My name", "owner"] {
            let denied = client.ai_directory_candidates(&mut tx, &access, named(name)).await?;
            assert!(denied.chats.is_empty() && denied.contacts.is_empty());
        }
        for name in ["", " ", "Dell\n"] {
            assert!(client.ai_directory_candidates(&mut tx, &access, named(name)).await.is_err());
        }
        sqlx::query("UPDATE directory SET payload=json_set(payload,'$.conversations[1].title','DELL')")
            .execute(&mut *tx).await?;
        let both = client.ai_directory_candidates(&mut tx, &access, named("Dell")).await?;
        assert_eq!(both.chats.len(), 2);
        assert!(both.chats.contains(&chat) && both.chats.contains(&group));
        assert_eq!(both.contacts, [peer]);
        sqlx::query("UPDATE directory SET payload=json_set(payload,'$.contacts',json('[]'))")
            .execute(&mut *tx).await?;
        let stale = client.ai_directory_candidates(&mut tx, &access, named("Dell")).await?;
        assert_eq!(stale.chats, [group]);
        assert!(stale.contacts.is_empty());
        tx.rollback().await?;
        let denied = client.change_ai_access(access.revision, AiData::Contacts, false).await?;
        let mut tx = client.db.begin().await?;
        assert!(client.ai_directory_candidates(&mut tx, &access, named("Dell")).await.is_err());
        for name in ["Dell", "laptop_1"] {
            let result = client.ai_directory_candidates(&mut tx, &denied, named(name)).await?;
            assert!(result.chats.is_empty() && result.contacts.is_empty());
        }
        tx.commit().await?;
        client.close().await;
        Ok(())
    }

    #[cfg(full_client)]
    #[tokio::test]
    async fn derived_search_index_obeys_revocations_without_changing_history() -> Result<()> {
        let root = tempfile::tempdir()?;
        let account = Uuid::new_v4();
        let device = Uuid::new_v4();
        let client = open(root.path(), account, device).await?;
        let payload = r#"{"text":"alpha","attachment":{"name":"beta.txt"}}"#;
        let insert = |seq| {
            sqlx::query("INSERT INTO inbox(seq,conversation_id,payload) VALUES(?, ?, ?)")
                .bind(seq)
                .bind(Uuid::new_v4().to_string())
                .bind(payload)
        };
        let index = |word: &'static str| {
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM ai_search_fts WHERE ai_search_fts MATCH ?",
            )
            .bind(word)
        };
        insert(1_i64).execute(&client.db).await?;
        assert_eq!(index("alpha").fetch_one(&client.db).await?, 1);
        let first = client.ai_access().await?;
        let denied = client
            .change_ai_access(first.revision, AiData::Messages, false)
            .await?;
        insert(2).execute(&client.db).await?;
        assert_eq!(index("alpha").fetch_one(&client.db).await?, 0);
        assert_eq!(index("beta").fetch_one(&client.db).await?, 2);
        let neither = client
            .change_ai_access(denied.revision, AiData::Attachments, false)
            .await?;
        insert(3).execute(&client.db).await?;
        assert_eq!(index("beta").fetch_one(&client.db).await?, 0);
        client.close().await;
        drop(client);
        let client = open(root.path(), account, device).await?;
        let restored = client.ai_access().await?;
        assert_ne!(restored.revision[0], neither.revision[0]);
        assert_eq!(restored.revision[1], neither.revision[1]);
        assert!(!restored.can_search());
        client
            .change_ai_access(restored.revision, AiData::Messages, true)
            .await?;
        assert_eq!(index("alpha").fetch_one(&client.db).await?, 3);
        assert_eq!(index("beta").fetch_one(&client.db).await?, 0);
        let intact: i64 = sqlx::query_scalar("SELECT count(*) FROM inbox WHERE payload=?")
            .bind(payload)
            .fetch_one(&client.db)
            .await?;
        assert_eq!(intact, 3);
        Ok(())
    }

    #[tokio::test]
    async fn native_access_is_persistent_and_old_tasks_never_revive() -> Result<()> {
        let root = tempfile::tempdir()?;
        let account = Uuid::new_v4();
        let device = Uuid::new_v4();
        let client = open(root.path(), account, device).await?;
        let first = client.ai_access().await?;
        for data in [
            AiData::Messages,
            AiData::Contacts,
            AiData::Groups,
            AiData::Attachments,
        ] {
            first.require(data)?;
        }
        client.check_ai_access(&first).await?;
        client.check_ai_access(&first).await?;
        let denied = client
            .change_ai_access(first.revision, AiData::Attachments, false)
            .await?;
        denied.require(AiData::Messages)?;
        assert!(denied.require(AiData::Attachments).is_err());
        assert!(
            client
                .change_ai_access(first.revision, AiData::Attachments, true)
                .await
                .is_err()
        );
        assert!(client.check_ai_access(&first).await.is_err());
        let other = open(root.path(), Uuid::new_v4(), device).await?;
        assert!(other.check_ai_access(&denied).await.is_err());
        other.ai_access().await?.require(AiData::Attachments)?;
        other.close().await;
        client.close().await;
        assert!(client.ai_access().await.is_err());
        drop(client);
        let client = open(root.path(), account, device).await?;
        let resumed = client.ai_access().await?;
        assert!(resumed.require(AiData::Attachments).is_err());
        assert!(client.check_ai_access(&denied).await.is_err());
        client.close().await;
        drop(client);
        let client = open(root.path(), account, Uuid::new_v4()).await?;
        assert!(client.check_ai_access(&resumed).await.is_err());
        let next = client.ai_access().await?;
        assert!(next.require(AiData::Attachments).is_err());
        let restored = client
            .change_ai_access(next.revision, AiData::Attachments, true)
            .await?;
        restored.require(AiData::Attachments)?;
        assert!(client.check_ai_access(&first).await.is_err());
        assert!(client.check_ai_access(&next).await.is_err());
        assert!(serde_json::from_str::<AiData>("\"private\"").is_err());
        assert!(serde_json::from_str::<AiData>("\"filesystem\"").is_err());
        Ok(())
    }
}
