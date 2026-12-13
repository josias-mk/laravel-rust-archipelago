use laravel::auth::Access;

use crate::iam::services::IamClient;

pub async fn allows(user_id: i64, permission: &str) -> laravel::Result<Access> {
    if IamClient::has_permission(user_id, permission).await? {
        Ok(Access::allow())
    } else {
        Ok(Access::deny("This action needs a permission you don't have."))
    }
}
