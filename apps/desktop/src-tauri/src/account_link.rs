//! The native receiver only accepts links while a browser sign-in is in progress.
use anyhow::{Result, anyhow, ensure};
use std::sync::Mutex;
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;
use zibblu_core::client::AccountBrowserSignIn;

#[derive(Default)]
pub(crate) struct AccountLinks {
    active: Mutex<Option<Callbacks>>,
}

struct Callbacks {
    links: mpsc::Sender<Zeroizing<String>>,
    cancel: Option<oneshot::Sender<()>>,
}

pub(crate) struct PendingLinks {
    links: mpsc::Receiver<Zeroizing<String>>,
    cancel: oneshot::Receiver<()>,
}

impl AccountLinks {
    pub(crate) fn begin(&self) -> Result<PendingLinks> {
        let mut active = self.active.lock().map_err(|_| anyhow!("Account sign-in unavailable"))?;
        ensure!(active.as_ref().is_none_or(|entry| entry.links.is_closed()),
            "Account sign-in is already in progress");
        let (sender, links) = mpsc::channel(4);
        let (cancel, canceled) = oneshot::channel();
        *active = Some(Callbacks { links: sender, cancel: Some(cancel) });
        Ok(PendingLinks { links, cancel: canceled })
    }

    pub(crate) fn deliver(&self, url: &str) {
        if url.len() > 8192 || !url.starts_with("https://zibblu-api.openurain.com/openurain/callback/") {
            return;
        }
        if let Ok(active) = self.active.lock()
            && let Some(active) = active.as_ref()
            && !active.links.is_closed() {
            let _ = active.links.try_send(Zeroizing::new(url.to_owned()));
        }
    }

    pub(crate) fn cancel(&self) {
        if let Ok(mut active) = self.active.lock()
            && let Some(cancel) = active.as_mut().and_then(|entry| entry.cancel.take()) {
            let _ = cancel.send(());
        }
    }
}

impl PendingLinks {
    pub(crate) fn ensure_not_canceled(&mut self) -> Result<()> {
        ensure!(
            matches!(self.cancel.try_recv(), Err(oneshot::error::TryRecvError::Empty)),
            "Account sign-in canceled"
        );
        Ok(())
    }

    pub(crate) async fn receive(&mut self, pending: &AccountBrowserSignIn) -> Result<Zeroizing<String>> {
        tokio::select! {
            biased;
            _ = &mut self.cancel => Err(anyhow!("Account sign-in canceled")),
            result = async {
                while let Some(link) = self.links.recv().await {
                    if pending.matches_app_link(&link) {
                        return Ok(link);
                    }
                }
                Err(anyhow!("Account sign-in unavailable"))
            } => result,
        }
    }
}
