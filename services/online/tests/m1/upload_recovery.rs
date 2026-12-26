use super::*;
use axum::{extract::Request, http::StatusCode, middleware::{Next,from_fn}, response::IntoResponse};
use std::sync::atomic::{AtomicUsize, Ordering};

// Run a real Client/Online/PG upload. A proxy repeatedly refuses a chunk,
// then loses the successful publication response on the manual retry.
#[tokio::test(flavor="multi_thread")]
async fn image_upload_recovers_from_online_rejections_and_lost_ack() -> Result<()> {
    let db = PgPoolOptions::new().max_connections(5)
        .connect(&std::env::var("ZIBBLU_TEST_DATABASE_URL")?).await?;
    let blocked = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicUsize::new(0));
    let attempts = blocked.clone();
    let published = finished.clone();
    let app = zibblu_online::router(db.clone()).await?.layer(from_fn(move |req:Request,next:Next| {
        let attempts = attempts.clone();
        let published = published.clone();
        async move {
            if req.method()=="PUT" && req.uri().path().contains("/chunks/") {
                let index=attempts.fetch_add(1,Ordering::SeqCst);
                if index==200 {tokio::time::sleep(Duration::from_secs(10)).await;}
                if index<100 {return StatusCode::SERVICE_UNAVAILABLE.into_response()}
            }
            let complete = req.uri().path().ends_with("/complete");
            let reply=next.run(req).await;
            if complete && reply.status().is_success() && published.fetch_add(1,Ordering::SeqCst)==0 {
                return StatusCode::BAD_GATEWAY.into_response()
            }
            reply
        }
    }));
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let server=format!("http://{}",listener.local_addr()?);
    let task=tokio::spawn(async move {axum::serve(listener,app).await});
    let dir=tempfile::tempdir()?;
    let suffix=&Uuid::new_v4().simple().to_string()[..9];
    let password=format!("local-fixture-{suffix}");
    let a=sign_in(dir.path(),&server,&format!("p_{suffix}"),&password,true).await?;
    let b=sign_in(dir.path(),&server,&format!("q_{suffix}"),&password,true).await?;
    a.add_contact(b.user.id).await?;
    b.respond_contact(a.user.id,true).await?;
    let chat=a.create_conversation(ConversationRequest::Direct{contact_id:b.user.id}).await?;
    a.sync().await?;
    let image=vec![137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,1,0,0,0,1,8,6,0,0,0,31,21,196,137,0,0,0,13,73,68,65,84,8,215,99,248,207,192,240,31,0,5,0,1,255,137,153,61,29,0,0,0,0,73,69,78,68,174,66,96,130];
    let id=a.queue_pasted_image(chat,image.clone()).await?.attachment.id;
    let wait = |expected:TransferStatus| {
        let a=a.clone();
        let blocked=blocked.clone();
        async move {
            for _ in 0..130 {
                a.resume_queued().await?;
                let transfer=a.transfers_for_ui().await?.into_iter().find(|row|row.attachment.id==id).unwrap();
                if transfer.status==expected {return Ok(transfer)}
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            anyhow::bail!("stalled after {} chunk requests",blocked.load(Ordering::SeqCst))
        }
    };
    let rejected=wait(TransferStatus::Failed).await?;
    assert!(rejected.error.is_some());
    assert_eq!(blocked.load(Ordering::SeqCst),3);
    assert_eq!(rejected.received,0);
    b.sync().await?;
    assert!(b.messages(chat,None).await?.items.is_empty());
    blocked.store(100,Ordering::SeqCst);
    a.resume(id,Direction::Upload).await?;
    let sent=wait(TransferStatus::Complete).await?;
    assert_eq!(sent.received,image.len() as u64);
    assert_eq!(finished.load(Ordering::SeqCst),2);
    b.sync().await?;
    assert_eq!(b.messages(chat,None).await?.items.len(),1);
    assert_eq!(b.read_attachment_chunk(id,0,image.len()).await?,image);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM messages WHERE attachment_id=$1").bind(id).fetch_one(&db).await?,1);
    blocked.store(200,Ordering::SeqCst);
    let other=b.queue_pasted_image(chat,image).await?.attachment.id;
    tokio::time::timeout(Duration::from_secs(3),async {
        while blocked.load(Ordering::SeqCst)==200 {tokio::time::sleep(Duration::from_millis(20)).await;}
        b.discard(other,Direction::Upload).await
    }).await??;
    assert!(!b.transfers().await?.iter().any(|t|t.attachment.id==other));
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM messages WHERE attachment_id=$1").bind(other).fetch_one(&db).await?,0);
    task.abort();
    Ok(())
}
