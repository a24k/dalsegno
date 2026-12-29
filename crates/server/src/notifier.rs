//! Draining the notification outbox (D-25).
//!
//! The row is marked after the send, so a crash between them repeats a message and never loses
//! one. Without a webhook, messages wait in the table.

use crate::runner::now_ms;
use dalsegno_app::fetch::{SharedDatabase, lock};
use dalsegno_app::notify::{SERVICE, render};
use dalsegno_app::settings::Operational;
use dalsegno_io::webhook::{Message, Webhook};
use dalsegno_store::notifications::Notification;
use serde_json::json;
use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::sleep;

/// How often the outbox is looked at.
const POLL_INTERVAL: Duration = Duration::from_secs(30);
/// The longest wait after failures.
const MAX_WAIT: Duration = Duration::from_secs(1800);
const BATCH: u32 = 20;

/// Announces that the service started, with how many interrupted jobs it put back and the
/// settings it left off.
pub fn announce_start(
    database: &SharedDatabase,
    requeued: usize,
    ignored: &[String],
) -> Result<(), String> {
    let now = now_ms();
    let body = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "requeued": requeued,
        "ignored": ignored,
    });
    let database = lock(database).map_err(|error| error.to_string())?;
    database
        .enqueue_notification(
            SERVICE,
            &format!("service:started:{now}"),
            &body.to_string(),
            now,
        )
        .map_err(|error| error.to_string())
}

/// What sending gives back, with a message safe to log.
pub type SendFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// Delivers a message.
pub trait Sender: Debug + Send + Sync + 'static {
    /// Sends a message.
    fn send(&self, message: Message) -> SendFuture;
}

impl Sender for Webhook {
    fn send(&self, message: Message) -> SendFuture {
        let hook = self.clone();
        Box::pin(async move {
            Webhook::send(&hook, &message)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// Sends what the outbox holds.
#[derive(Debug)]
pub struct Notifier {
    database: SharedDatabase,
    sender: Arc<dyn Sender>,
    public_url: Option<String>,
    settings: watch::Receiver<Operational>,
    poll: Duration,
}

impl Notifier {
    /// Makes a notifier, which shows times in the zone `settings` gives when it sends.
    pub fn new(
        database: SharedDatabase,
        sender: Arc<dyn Sender>,
        public_url: Option<String>,
        settings: watch::Receiver<Operational>,
    ) -> Self {
        Self {
            database,
            sender,
            public_url,
            settings,
            poll: POLL_INTERVAL,
        }
    }

    /// Runs until `shutdown` turns true. Failures make it wait longer, up to a limit.
    pub async fn run(self, mut shutdown: watch::Receiver<bool>) {
        let mut failures: u32 = 0;
        while !*shutdown.borrow() {
            match self.drain().await {
                Ok(()) => failures = 0,
                Err(error) => {
                    failures = failures.saturating_add(1);
                    tracing::warn!(error, failures, "notification not sent");
                }
            }
            let wait = self
                .poll
                .saturating_mul(1 << failures.min(16))
                .min(MAX_WAIT.max(self.poll));
            tokio::select! {
                () = sleep(wait) => {}
                _ = shutdown.changed() => {}
            }
        }
    }

    /// Sends in order, and stops at the first failure so that order holds.
    async fn drain(&self) -> Result<(), String> {
        for notification in self.pending()? {
            let zone = self.settings.borrow().timezone;
            let message = render(&notification, self.public_url.as_deref(), zone, now_ms());
            let sent = self.sender.send(message).await;
            let database = lock(&self.database).map_err(|error| error.to_string())?;
            match sent {
                Ok(()) => database.mark_notification_sent(notification.id, now_ms()),
                Err(error) => {
                    database
                        .note_notification_attempt(notification.id)
                        .map_err(|stored| stored.to_string())?;
                    return Err(error);
                }
            }
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn pending(&self) -> Result<Vec<Notification>, String> {
        let database = lock(&self.database).map_err(|error| error.to_string())?;
        database
            .pending_notifications(BATCH)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Tz;
    use dalsegno_app::fetch::FetchLimits;
    use dalsegno_app::notify::SUMMARY;
    use dalsegno_store::database::Database;
    use std::sync::Mutex;

    #[derive(Debug, Default)]
    struct Recording {
        sent: Mutex<Vec<Message>>,
        failures: Mutex<u32>,
    }

    impl Sender for Arc<Recording> {
        fn send(&self, message: Message) -> SendFuture {
            let this = Arc::clone(self);
            Box::pin(async move {
                let mut failures = this.failures.lock().unwrap();
                if *failures > 0 {
                    *failures -= 1;
                    return Err("offline".to_string());
                }
                this.sent.lock().unwrap().push(message);
                Ok(())
            })
        }
    }

    fn database(subjects: &[&str]) -> SharedDatabase {
        let database = Database::open_in_memory().unwrap();
        for subject in subjects {
            database
                .enqueue_notification("other", subject, "{}", 0)
                .unwrap();
        }
        Arc::new(Mutex::new(database))
    }

    fn settings() -> watch::Receiver<Operational> {
        watch::channel(Operational {
            limits: FetchLimits::default(),
            daily_summary: None,
            timezone: Tz::Asia__Tokyo,
        })
        .1
    }

    fn notifier(database: &SharedDatabase, sender: &Arc<Recording>) -> Notifier {
        Notifier {
            database: Arc::clone(database),
            sender: Arc::new(Arc::clone(sender)),
            public_url: None,
            settings: settings(),
            poll: Duration::from_millis(2),
        }
    }

    fn pending(database: &SharedDatabase) -> usize {
        lock(database)
            .unwrap()
            .pending_notifications(100)
            .unwrap()
            .len()
    }

    #[tokio::test]
    async fn everything_waiting_goes_out_in_order() {
        let database = database(&["a", "b"]);
        let sender = Arc::new(Recording::default());

        notifier(&database, &sender).drain().await.unwrap();

        assert_eq!(pending(&database), 0);
        let sent = sender.sent.lock().unwrap();
        let texts: Vec<_> = sent.iter().map(|message| message.text.as_str()).collect();
        assert_eq!(texts, ["a", "b"]);
    }

    #[tokio::test]
    async fn times_are_in_the_configured_zone() {
        let database = database(&[]);
        lock(&database)
            .unwrap()
            .enqueue_notification(SUMMARY, "summary:1", r#"{"since":1793797200000}"#, 0)
            .unwrap();
        let sender = Arc::new(Recording::default());

        notifier(&database, &sender).drain().await.unwrap();

        let sent = sender.sent.lock().unwrap();
        assert!(sent[0].text.contains("11/04 22:00 JST"), "{}", sent[0].text);
    }

    #[tokio::test]
    async fn a_failure_stops_the_batch_and_keeps_the_rest() {
        let database = database(&["a", "b"]);
        let sender = Arc::new(Recording::default());
        *sender.failures.lock().unwrap() = 1;

        assert!(notifier(&database, &sender).drain().await.is_err());

        assert_eq!(pending(&database), 2);
        assert!(sender.sent.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_start_is_announced_with_the_jobs_it_requeued() {
        let database = database(&[]);
        let sender = Arc::new(Recording::default());

        announce_start(&database, 3, &[]).unwrap();
        notifier(&database, &sender).drain().await.unwrap();

        let sent = sender.sent.lock().unwrap();
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0].title(),
            format!("Service started: dalsegno {version}")
        );
        assert_eq!(sent[0].text, "Requeued 3 interrupted jobs.");
    }

    #[tokio::test]
    async fn the_loop_recovers_after_a_failure() {
        let database = database(&["a"]);
        let sender = Arc::new(Recording::default());
        *sender.failures.lock().unwrap() = 2;
        let (stop, shutdown) = watch::channel(false);
        let running = tokio::spawn(notifier(&database, &sender).run(shutdown));

        for _ in 0..500 {
            if pending(&database) == 0 {
                break;
            }
            sleep(Duration::from_millis(2)).await;
        }
        stop.send(true).unwrap();
        running.await.unwrap();

        assert_eq!(pending(&database), 0);
    }
}
