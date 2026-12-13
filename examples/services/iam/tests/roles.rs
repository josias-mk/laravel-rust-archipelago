use app::actions::assign_role::assign_role;
use app::models::{Permission, Role, User};
use app::rpc::grants::grants;
use common::iam::IamCacheKey;
use common::iam::rpc::Grants;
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

#[laravel::test]
async fn ada_receives_each_permission_of_her_roles_once(app: Application) -> laravel::Result<()> {
    let ada = register_ada(&app).await;
    let analyst = create!(Role { name: "analyst" }).await?;
    let auditor = create!(Role { name: "auditor" }).await?;
    let read = create!(Permission { name: "statistics.read" }).await?;
    let export = create!(Permission { name: "statistics.export" }).await?;
    analyst.permissions().attach([read.id]).await?;
    auditor.permissions().attach([read.id, export.id]).await?;
    ada.roles().attach([analyst.id, auditor.id]).await?;

    let granted = grants(Grants { user_id: ada.id }).await?;

    assert_eq!(granted, Some(vec!["statistics.export".to_string(), "statistics.read".to_string()]));

    Ok(())
}
