use app::actions::assign_role::assign_role;
use app::models::{Role, User};
use common::iam::IamCacheKey;
use laravel::cache;
use laravel::config::cache::StoreConfig;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};

async fn register_ada(app: &Application) -> User {
    let body: Value = app
        .post("/api/v1/register")
        .json(json!({ "name": "Ada", "email": "ada@example.com", "password": "correct-horse" }))
        .await
        .assert_created()
        .json();
    let id = body["id"].as_i64().expect("the id of Ada");

    User::find_or_fail(id).await.expect("Ada is registered")
}

#[laravel::test]
async fn giving_ada_a_role_forgets_the_permissions_kept_for_her(app: Application) -> laravel::Result<()> {
    let ada = register_ada(&app).await;
    let analyst = create!(Role { name: "analyst" }).await?;
    let kept = IamCacheKey::grants(ada.id);
    cache::store("distributed")?.put(kept.as_str(), Vec::<String>::new(), 7.days()).await?;

    assign_role(&ada, analyst.id).await?;

    assert_eq!(ada.roles().count().await?, 1);
    assert!(!cache::store("distributed")?.has(kept.as_str()).await?);
    assert_eq!(laravel::config().cache.stores["distributed"], StoreConfig::Memory);

    Ok(())
}
