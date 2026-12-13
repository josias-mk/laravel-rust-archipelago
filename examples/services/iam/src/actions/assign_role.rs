use common::iam::IamCacheKey;
use laravel::cache;

use crate::models::User;

pub async fn assign_role(user: &User, role_id: i64) -> laravel::Result<()> {
    user.roles().attach(role_id).await?;
    cache::store("distributed")?
        .forget(IamCacheKey::grants(user.id).as_str())
        .await?;

    Ok(())
}
