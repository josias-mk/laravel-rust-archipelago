use app::models::User;
use common::foundation::enums::Locale;
use common::iam::events::UserRegistered;
use laravel::testing::prelude::*;
use archipelago::testing::stream;
use serde_json::json;

#[laravel::test]
async fn each_user_keeps_the_language_their_browser_asks_for(app: Application) -> laravel::Result<()> {
    app.post("/api/v1/register")
        .header("accept-language", "fr-FR,fr;q=0.9,en;q=0.8")
        .json(json!({ "name": "Ada", "email": "ada@example.com", "password": "correct-horse" }))
        .await
        .assert_created();
    app.post("/api/v1/register")
        .header("accept-language", "de-DE,de;q=0.9")
        .json(json!({ "name": "Bob", "email": "bob@example.com", "password": "correct-horse" }))
        .await
        .assert_created();

    let locales: Vec<_> = User::query()
        .order_by("id")
        .get()
        .await?
        .into_iter()
        .map(|user| (user.name, user.locale))
        .collect();
    assert_eq!(locales, [("Ada".to_owned(), Locale::Fr), ("Bob".to_owned(), Locale::En)]);

    Ok(())
}

#[laravel::test]
async fn registering_announces_the_user(app: Application) {
    let streams = stream::fake().await;

    app.post("/api/v1/register")
        .json(json!({ "name": "Ada", "email": "ada@example.com", "password": "correct-horse" }))
        .await
        .assert_created();

    streams.assert_emitted_where::<UserRegistered>(|event| event.user_id > 0);
}
