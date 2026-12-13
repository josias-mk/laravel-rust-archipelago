use common::iam::events::UserRegistered;
use common::iam::shadows::UserShadow;
use laravel::model::create;
use laravel::{db, mail};
use archipelago::stream::{HandleOnce, stream_handler};

use crate::mail::Welcome;
use crate::models::{Notification, NotificationType};

// The table allows another row for Ada; HandleOnce filters repeated deliveries.
#[stream_handler(interceptors = [HandleOnce])]
pub async fn send_welcome(event: UserRegistered) -> laravel::Result<()> {
    let user = UserShadow::find_or_fail(event.user_id).await?;

    // The row and the queued mail commit together.
    db::transaction(async |_tx| {
        create!(Notification {
            user_id: user.id,
            r#type: NotificationType::Welcome,
        })
        .await?;

        // The queued mail is released only after the transaction commits.
        mail::to(&user.email)
            .queue(Welcome { name: user.name.clone(), locale: user.locale.clone() })
            .await?;

        Ok(())
    })
    .await
}
