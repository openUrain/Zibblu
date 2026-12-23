use super::*;
use zibblu_core::{AiData, AiDirectoryScope, AiSearch};

#[tokio::test(flavor = "multi_thread")]
async fn current_device_membership_and_recall_are_checked_without_waiting_for_sync() -> Result<()> {
    let db = PgPoolOptions::new()
        .max_connections(4)
        .connect(&std::env::var("ZIBBLU_TEST_DATABASE_URL")?)
        .await?;
    let app = zibblu_online::router(db.clone()).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let server = format!("http://{}", listener.local_addr()?);
    let task = tokio::spawn(async move { axum::serve(listener, app).await });
    let root = tempfile::tempdir()?;
    let suffix = &Uuid::new_v4().simple().to_string()[..9];
    let password = format!("local-fixture-{suffix}");
    let alice = sign_in(
        root.path(),
        &server,
        &format!("a_{suffix}"),
        &password,
        true,
    )
    .await?;
    let bob_handle = format!("b_{suffix}");
    let bob = sign_in(root.path(), &server, &bob_handle, &password, true).await?;
    alice.add_contact(bob.user.id).await?;
    bob.respond_contact(alice.user.id, true).await?;
    let chat = alice
        .create_conversation(ConversationRequest::Direct {
            contact_id: bob.user.id,
        })
        .await?;
    send(&alice, chat, "local fixture").await?;
    bob.sync().await?;
    let seq = bob.messages(chat, None).await?.items[0].seq;
    let third = sign_in(
        root.path(),
        &server,
        &format!("c_{suffix}"),
        &password,
        true,
    )
    .await?;
    alice.add_contact(third.user.id).await?;
    third.respond_contact(alice.user.id, true).await?;
    let create = || ConversationRequest::Group {
        title: "Research Group".into(),
        contact_ids: vec![bob.user.id, third.user.id],
    };
    let group = alice.create_conversation(create()).await?;
    bob.sync().await?;
    let all = bob.ai_access().await?;
    let roster = bob
        .ai_directory(&all, AiDirectoryScope::Group("Research Group"))
        .await?;
    assert_eq!(roster.conversations.len(), 1);
    let selected = &roster.conversations[0];
    assert_eq!(selected.id, group);
    assert_eq!(selected.members.len(), 3);
    assert!(selected.members.iter().all(|entry| entry.handle.is_empty()));
    bob.check_ai_context(&all, &[group], &[], &[]).await?;
    assert!(
        bob.check_ai_context(&all, &[group], &[seq], &[])
            .await
            .is_err()
    );
    let other_group = alice.create_conversation(create()).await?;
    bob.sync().await?;
    assert_eq!(
        bob.ai_directory(&all, AiDirectoryScope::Group("Research Group"))
            .await?
            .conversations
            .len(),
        2
    );
    let no_groups = bob
        .change_ai_access(all.revision, AiData::Groups, false)
        .await?;
    assert!(
        bob.ai_directory(&no_groups, AiDirectoryScope::Group("Research Group"))
            .await
            .is_err()
    );
    assert!(
        bob.ai_directory(&no_groups, AiDirectoryScope::NamedChat("Research Group"))
            .await?
            .conversations
            .is_empty()
    );
    let attached = bob
        .ai_directory(&no_groups, AiDirectoryScope::Attached(&[group]))
        .await?;
    assert_eq!(attached.conversations[0].title.as_deref(), Some("Group"));
    bob.change_ai_access(no_groups.revision, AiData::Groups, true)
        .await?;
    bob.delete_conversation(group).await?;
    let current = bob.ai_access().await?;
    assert!(
        bob.check_ai_context(&current, &[group], &[], &[])
            .await
            .is_err()
    );
    assert!(
        bob.ai_directory(&current, AiDirectoryScope::Attached(&[group]))
            .await?
            .conversations
            .is_empty()
    );
    let first = bob.ai_access().await?;
    let public = bob
        .ai_directory(&first, AiDirectoryScope::Contact(&alice.user.handle))
        .await?;
    assert_eq!(public.contacts.len(), 1);
    assert!(public.remarks.is_empty() && public.conversations.is_empty());
    let target = bob
        .ai_directory(&first, AiDirectoryScope::NamedChat(&alice.user.handle))
        .await?;
    assert_eq!(target.conversations[0].id, chat);
    assert!(target.conversations[0].preview.is_none());
    assert!(
        bob.ai_directory(&first, AiDirectoryScope::NamedChat("unrelated"))
            .await?
            .conversations
            .is_empty()
    );
    for _ in 0..2 {
        bob.check_ai_context(&first, &[chat], &[seq], &[alice.user.id])
            .await?;
    }
    assert!(
        bob.check_ai_context(&first, &[Uuid::new_v4()], &[], &[])
            .await
            .is_err()
    );
    assert!(
        bob.check_ai_context(&first, &[chat], &[], &[Uuid::new_v4()])
            .await
            .is_err()
    );
    assert!(
        bob.check_ai_context(&first, &[], &[seq], &[])
            .await
            .is_err()
    );
    let denied = bob
        .change_ai_access(first.revision, AiData::Contacts, false)
        .await?;
    assert!(
        bob.ai_directory(&denied, AiDirectoryScope::Contact(&alice.user.handle))
            .await
            .is_err()
    );
    assert!(
        bob.ai_directory(&denied, AiDirectoryScope::NamedChat(&alice.user.handle))
            .await?
            .conversations
            .is_empty()
    );
    let target = bob
        .ai_directory(&denied, AiDirectoryScope::Attached(&[chat]))
        .await?;
    assert!(
        target.conversations[0]
            .members
            .iter()
            .all(|entry| entry.handle.is_empty())
    );
    assert!(
        bob.check_ai_context(&first, &[chat], &[seq], &[])
            .await
            .is_err()
    );
    assert!(
        bob.check_ai_context(&denied, &[chat], &[seq], &[alice.user.id])
            .await
            .is_err()
    );
    bob.check_ai_context(&denied, &[chat], &[seq], &[]).await?;
    let scopes = || {
        [
            AiScope::Selected {
                sequences: vec![seq],
            },
            AiScope::Recent { limit: 8 },
            AiScope::Search(AiSearch {
                query: "fixture".into(),
                sender: None,
                since: None,
                until: None,
                near: None,
                files_only: false,
            }),
        ]
    };
    for scope in scopes() {
        let messages = bob.read_ai_context(&denied, chat, scope).await?;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text.as_deref(), Some("local fixture"));
        assert!(messages[0].sender.is_empty());
    }
    alice.recall_message(chat, seq).await?;
    // The ordinary cache is intentionally stale. AI must check the exact
    // candidate IDs before loading any selected, recent or searched content.
    assert_eq!(
        bob.messages(chat, None).await?.items[0].text.as_deref(),
        Some("local fixture")
    );
    for scope in scopes() {
        assert!(bob.read_ai_context(&denied, chat, scope).await.is_err());
    }
    assert!(
        bob.check_ai_context(&denied, &[chat], &[seq], &[])
            .await
            .is_err()
    );
    // The local cache still contains the message. A newly inactive member must
    // be denied even when the chat and its previous membership are still local.
    sqlx::query("UPDATE members SET active=false WHERE account_id=$1 AND conversation_id=$2")
        .bind(bob.user.id)
        .bind(chat)
        .execute(&db)
        .await?;
    assert!(
        bob.check_ai_context(&denied, &[chat], &[], &[])
            .await
            .is_err()
    );
    sqlx::query("UPDATE members SET active=false WHERE account_id=$1 AND conversation_id=$2")
        .bind(bob.user.id)
        .bind(other_group)
        .execute(&db)
        .await?;
    for scope in [
        AiDirectoryScope::Group("Research Group"),
        AiDirectoryScope::Attached(&[other_group]),
    ] {
        assert!(bob.ai_directory(&denied, scope).await.is_err());
    }
    let restored = bob
        .change_ai_access(denied.revision, AiData::Contacts, true)
        .await?;
    let person = || AiDirectoryScope::Contact(&alice.user.handle);
    assert_eq!(
        bob.ai_directory(&restored, person()).await?.contacts.len(),
        1
    );
    alice.remove_contact(bob.user.id).await?;
    assert!(bob.ai_directory(&restored, person()).await.is_err());
    bob.change_ai_access(restored.revision, AiData::Contacts, false)
        .await?;
    bob.logout().await?;
    drop(bob);
    let bob = sign_in(root.path(), &server, &bob_handle, &password, false).await?;
    let resumed = bob.ai_access().await?;
    assert!(!resumed.contacts);
    assert!(bob.check_ai_context(&denied, &[], &[], &[]).await.is_err());
    bob.check_ai_context(&resumed, &[], &[], &[]).await?;
    let http = reqwest::Client::builder().no_proxy().build()?;
    http.delete(format!("{server}/v2/session"))
        .bearer_auth(bob.session_token())
        .send()
        .await?
        .error_for_status()?;
    assert!(bob.check_ai_context(&resumed, &[], &[], &[]).await.is_err());
    task.abort();
    Ok(())
}
