use app::mail::Welcome;
use app::models::Notification;
use common::iam::events::UserRegistered;
use common::iam::shadows::UserShadow;
use laravel::mail;
use laravel::testing::prelude::*;
use archipelago::testing::{shadow, stream};
use serde_json::json;

#[laravel::test]
async fn a_registration_is_welcomed_once(_app: Application) -> laravel::Result<()> {
    // iam announces Ada's copy before UserRegistered arrives.
    let ada: UserShadow = serde_json::from_value(json!({
        "id": 42,
        "name": "Ada",
        "email": "ada@example.com",
        "locale": "fr",
        "created_at": laravel::now().timestamp(),
        "updated_at": laravel::now().timestamp(),
    }))?;
    shadow::announce(ada).await?;
    let mails = mail::fake();
    let _streams = stream::fake().await;
    let envelope = stream::envelope(&UserRegistered { user_id: 42 })?;

    stream::receive(&envelope).await?;
    stream::receive(&envelope).await?;

    assert_eq!(Notification::query().count().await?, 1);
    mails.assert_queued_times::<Welcome>(1);

    Ok(())
}
