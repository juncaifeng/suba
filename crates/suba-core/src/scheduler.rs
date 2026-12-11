use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;

use crate::ops;
use crate::Core;

/// Background poller. Ticks every 30s and refreshes feeds whose interval elapsed.
pub fn spawn(core: Arc<Core>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let semaphore = Arc::new(Semaphore::new(4));
        loop {
            let due = match core.store.due_feeds(crate::util::now()) {
                Ok(due) => due,
                Err(e) => {
                    tracing::warn!(error = %e, "scheduler: cannot list due feeds");
                    Vec::new()
                }
            };
            for feed in due {
                let permit = match semaphore.clone().acquire_owned().await {
                    Ok(permit) => permit,
                    Err(_) => return,
                };
                let core = core.clone();
                tokio::spawn(async move {
                    if let Err(e) = ops::refresh_feed(&core, feed.id).await {
                        tracing::warn!(feed = feed.id, url = %feed.url, error = %e, "refresh failed");
                    }
                    drop(permit);
                });
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    })
}
